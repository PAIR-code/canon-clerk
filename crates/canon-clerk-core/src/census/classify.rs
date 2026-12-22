// Copyright 2026 Google LLC
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Zero-open file-type classification, selective 8 KiB peeking, and top-level directory rollups.

use super::walk::{WalkedFile, classify_io_error_reason};
use crate::caseload::{
    CensusDirectoryRollup, CensusEntry, CensusEntryKind, CensusInaccessibleEntry,
};
use crate::policy::{
    ContentClass, MAX_BINARY_SNIFF_BYTES, WorkspaceFileTypeRegistry, extract_shebang_from_bytes,
    is_binary_bytes,
};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

const KNOWN_BINARY_FILE_TYPES: &[&str] = &["archive", "font", "image", "pdf", "wasm"];
const BYTES_PER_ESTIMATED_TOKEN: u64 = 4;

pub(super) struct ClassifiedInventory {
    pub(super) entries: Vec<CensusEntry>,
    pub(super) directory_rollups: Vec<CensusDirectoryRollup>,
    pub(super) total_bytes: u64,
    pub(super) text_files: usize,
    pub(super) text_bytes: u64,
    pub(super) estimated_text_tokens: u64,
    pub(super) binary_files: usize,
    pub(super) binary_bytes: u64,
}

/// Classifies walked files using zero-open static `FileTypeCatalog` rules and selective 8 KiB
/// prefix peeking for ambiguous files, then computes sorted top-level directory rollups.
pub(super) fn classify_and_rollup(
    walked_files: Vec<WalkedFile>,
    registry: &WorkspaceFileTypeRegistry,
    inaccessible_entries: &mut Vec<CensusInaccessibleEntry>,
) -> ClassifiedInventory {
    let mut entries = Vec::with_capacity(walked_files.len());
    let mut total_bytes: u64 = 0;
    let mut text_files: usize = 0;
    let mut text_bytes: u64 = 0;
    let mut estimated_text_tokens: u64 = 0;
    let mut binary_files: usize = 0;
    let mut binary_bytes: u64 = 0;

    for file in walked_files {
        match classify_single_file(&file, registry) {
            Ok(entry) => {
                total_bytes = total_bytes.saturating_add(entry.bytes);
                match entry.content_class {
                    ContentClass::Text => {
                        text_files += 1;
                        text_bytes = text_bytes.saturating_add(entry.bytes);
                        if let Some(tokens) = entry.estimated_tokens {
                            estimated_text_tokens = estimated_text_tokens.saturating_add(tokens);
                        }
                    }
                    ContentClass::Binary => {
                        binary_files += 1;
                        binary_bytes = binary_bytes.saturating_add(entry.bytes);
                    }
                }
                entries.push(entry);
            }
            Err(err) => {
                let reason = classify_io_error_reason(&err);
                tracing::warn!(
                    path = %file.rel_path,
                    reason = %reason,
                    "census skipped ambiguous file that failed 8 KiB prefix peek"
                );
                inaccessible_entries.push(CensusInaccessibleEntry {
                    path: file.rel_path,
                    entry_kind: CensusEntryKind::File,
                    reason,
                });
            }
        }
    }

    entries.sort_by(|a, b| a.path.cmp(&b.path));
    inaccessible_entries.sort_by(|a, b| a.path.cmp(&b.path));
    inaccessible_entries.dedup_by(|a, b| a.path == b.path);

    let directory_rollups = build_directory_rollups(&entries);

    ClassifiedInventory {
        entries,
        directory_rollups,
        total_bytes,
        text_files,
        text_bytes,
        estimated_text_tokens,
        binary_files,
        binary_bytes,
    }
}

fn estimate_tokens_for_class(bytes: u64, content_class: ContentClass) -> Option<u64> {
    match content_class {
        ContentClass::Text => Some(bytes / BYTES_PER_ESTIMATED_TOKEN),
        ContentClass::Binary => None,
    }
}

fn classify_single_file(
    file: &WalkedFile,
    registry: &WorkspaceFileTypeRegistry,
) -> io::Result<CensusEntry> {
    let scope_dir = Path::new(&file.rel_path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty());
    let catalog = registry.catalog_for_scope(scope_dir);
    let static_tags = catalog.classify_path_static(&file.rel_path);

    if !static_tags.is_empty() {
        let content_class = if static_tags
            .iter()
            .any(|tag| KNOWN_BINARY_FILE_TYPES.contains(&tag.as_str()))
        {
            ContentClass::Binary
        } else {
            ContentClass::Text
        };
        return Ok(CensusEntry {
            path: file.rel_path.clone(),
            bytes: file.bytes,
            estimated_tokens: estimate_tokens_for_class(file.bytes, content_class),
            content_class,
            file_types: static_tags,
            shebang: None,
        });
    }

    let head = read_prefix_bytes(&file.abs_path, MAX_BINARY_SNIFF_BYTES)?;
    let content_class = if is_binary_bytes(&head) {
        ContentClass::Binary
    } else {
        ContentClass::Text
    };
    let shebang = if content_class == ContentClass::Text {
        extract_shebang_from_bytes(&head).map(str::to_string)
    } else {
        None
    };
    let file_types = catalog.classify_path_with_head(&file.rel_path, &head);

    Ok(CensusEntry {
        path: file.rel_path.clone(),
        bytes: file.bytes,
        estimated_tokens: estimate_tokens_for_class(file.bytes, content_class),
        content_class,
        file_types,
        shebang,
    })
}

fn read_prefix_bytes(path: &Path, max_bytes: usize) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let mut buf = Vec::with_capacity(max_bytes.min(1024));
    file.take(max_bytes as u64).read_to_end(&mut buf)?;
    Ok(buf)
}

fn build_directory_rollups(entries: &[CensusEntry]) -> Vec<CensusDirectoryRollup> {
    let mut by_dir: BTreeMap<String, CensusDirectoryRollup> = BTreeMap::new();
    for entry in entries {
        let dir_key = top_level_directory(&entry.path).to_string();
        let rollup = by_dir
            .entry(dir_key.clone())
            .or_insert_with(|| CensusDirectoryRollup {
                directory: dir_key,
                text_files: 0,
                text_bytes: 0,
                estimated_text_tokens: 0,
                text_file_type_counts: BTreeMap::new(),
                binary_files: 0,
                binary_bytes: 0,
                binary_file_type_counts: BTreeMap::new(),
            });
        match entry.content_class {
            ContentClass::Text => {
                rollup.text_files += 1;
                rollup.text_bytes = rollup.text_bytes.saturating_add(entry.bytes);
                if let Some(tokens) = entry.estimated_tokens {
                    rollup.estimated_text_tokens =
                        rollup.estimated_text_tokens.saturating_add(tokens);
                }
                for ft in &entry.file_types {
                    *rollup.text_file_type_counts.entry(ft.clone()).or_insert(0) += 1;
                }
            }
            ContentClass::Binary => {
                rollup.binary_files += 1;
                rollup.binary_bytes = rollup.binary_bytes.saturating_add(entry.bytes);
                for ft in &entry.file_types {
                    *rollup
                        .binary_file_type_counts
                        .entry(ft.clone())
                        .or_insert(0) += 1;
                }
            }
        }
    }
    by_dir.into_values().collect()
}

fn top_level_directory(rel_path: &str) -> &str {
    match rel_path.split_once('/') {
        Some((top, _)) => top,
        None => ".",
    }
}
