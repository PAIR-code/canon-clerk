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
    pub(super) total_estimated_tokens: u64,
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
    let mut total_estimated_tokens: u64 = 0;

    for file in walked_files {
        match classify_single_file(&file, registry) {
            Ok(entry) => {
                total_bytes = total_bytes.saturating_add(entry.bytes);
                total_estimated_tokens =
                    total_estimated_tokens.saturating_add(entry.estimated_tokens);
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
        total_estimated_tokens,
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
    let estimated_tokens = file.bytes / BYTES_PER_ESTIMATED_TOKEN;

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
            estimated_tokens,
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
        estimated_tokens,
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
                file_count: 0,
                total_bytes: 0,
                estimated_tokens: 0,
                file_type_counts: BTreeMap::new(),
            });
        rollup.file_count += 1;
        rollup.total_bytes = rollup.total_bytes.saturating_add(entry.bytes);
        rollup.estimated_tokens = rollup
            .estimated_tokens
            .saturating_add(entry.estimated_tokens);
        for ft in &entry.file_types {
            *rollup.file_type_counts.entry(ft.clone()).or_insert(0) += 1;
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
