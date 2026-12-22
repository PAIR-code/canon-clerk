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

//! Workspace-hermetic `.gitignore`-aware directory walker for `census`.

use super::{CensusError, CensusOptions};
use crate::caseload::{CensusEntryKind, CensusInaccessibleEntry, CensusInaccessibleReason};
use crate::discover::normalize_workspace_path;
use crate::policy::{PolicyFilePathKind, classify_file_types_file_path};
use ignore::{DirEntry, WalkBuilder};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const FALLBACK_PRUNE_ANY_DEPTH: &[&str] = &["node_modules", ".venv", "__pycache__"];
const FALLBACK_PRUNE_ROOT_ONLY: &[&str] = &["target", "dist", "build"];

pub(super) struct WalkedFile {
    pub(super) rel_path: String,
    pub(super) abs_path: PathBuf,
    pub(super) bytes: u64,
}

pub(super) struct WalkOutput {
    pub(super) files: Vec<WalkedFile>,
    pub(super) raw_file_types: BTreeMap<String, String>,
    pub(super) inaccessible_entries: Vec<CensusInaccessibleEntry>,
    pub(super) fallback_prune_applied: bool,
    pub(super) truncated: bool,
}

/// Validates that `root_dir` exists, is a directory, and is readable before walking.
pub(super) fn validate_target_root(root_dir: &Path) -> Result<(), CensusError> {
    let display_path = root_dir.to_string_lossy().into_owned();
    let meta = fs::metadata(root_dir).map_err(|err| CensusError::MissingOrUnreadableRoot {
        path: display_path.clone(),
        message: err.to_string(),
    })?;
    if !meta.is_dir() {
        return Err(CensusError::NotADirectory { path: display_path });
    }
    fs::read_dir(root_dir).map_err(|err| CensusError::MissingOrUnreadableRoot {
        path: display_path,
        message: err.to_string(),
    })?;
    Ok(())
}

/// Walks `root_dir` in canonical lexicographical filename order with workspace-hermetic ignore rules.
pub(super) fn walk_target_tree(
    root_dir: &Path,
    options: &CensusOptions,
) -> Result<WalkOutput, CensusError> {
    validate_target_root(root_dir)?;

    let fallback_prune_applied = !root_dir.join(".gitignore").is_file();
    let mut builder = WalkBuilder::new(root_dir);
    builder
        .git_ignore(true)
        .git_exclude(true)
        .require_git(false)
        .git_global(false)
        .parents(false)
        .ignore(false)
        .follow_links(false)
        .hidden(false)
        .sort_by_file_name(|a, b| a.cmp(b))
        .filter_entry(move |entry| should_visit_entry(entry, fallback_prune_applied));

    if let Some(max_depth) = options.max_depth {
        builder.max_depth(Some(max_depth.get()));
    }

    let max_files = options.max_files.get();
    let mut files = Vec::new();
    let mut raw_file_types = BTreeMap::new();
    let mut inaccessible_entries = Vec::new();
    let mut truncated = false;

    for result in builder.build() {
        match result {
            Ok(entry) => {
                if entry.depth() == 0 {
                    continue;
                }
                if !handle_walk_entry(
                    root_dir,
                    &entry,
                    max_files,
                    &mut files,
                    &mut raw_file_types,
                    &mut inaccessible_entries,
                    &mut truncated,
                ) {
                    break;
                }
            }
            Err(err) => {
                record_walk_error(root_dir, &err, &mut inaccessible_entries);
            }
        }
    }

    Ok(WalkOutput {
        files,
        raw_file_types,
        inaccessible_entries,
        fallback_prune_applied,
        truncated,
    })
}

fn should_visit_entry(entry: &DirEntry, fallback_prune_applied: bool) -> bool {
    if entry.depth() == 0 {
        return true;
    }
    let is_dir = entry.file_type().is_some_and(|ft| ft.is_dir());
    if !is_dir {
        return true;
    }
    let Some(name) = entry.file_name().to_str() else {
        return true;
    };
    if name == ".git" {
        return false;
    }
    if fallback_prune_applied {
        if FALLBACK_PRUNE_ANY_DEPTH.contains(&name) {
            return false;
        }
        if entry.depth() == 1 && FALLBACK_PRUNE_ROOT_ONLY.contains(&name) {
            return false;
        }
    }
    true
}

fn handle_walk_entry(
    root_dir: &Path,
    entry: &DirEntry,
    max_files: usize,
    files: &mut Vec<WalkedFile>,
    raw_file_types: &mut BTreeMap<String, String>,
    inaccessible_entries: &mut Vec<CensusInaccessibleEntry>,
    truncated: &mut bool,
) -> bool {
    let abs_path = entry.path();
    let Some(rel_path) = relative_posix_path(root_dir, abs_path) else {
        return true;
    };

    let Some(file_type) = entry.file_type() else {
        return true;
    };

    if file_type.is_symlink() {
        check_symlink_entry(&rel_path, abs_path, inaccessible_entries);
        return true;
    }

    if !file_type.is_file() {
        return true;
    }

    maybe_collect_file_types_yaml(&rel_path, abs_path, raw_file_types, inaccessible_entries);

    if files.len() >= max_files {
        *truncated = true;
        return false;
    }

    match entry.metadata() {
        Ok(meta) => {
            files.push(WalkedFile {
                rel_path,
                abs_path: abs_path.to_path_buf(),
                bytes: meta.len(),
            });
        }
        Err(err) => {
            let reason = classify_ignore_error_reason(&err);
            tracing::warn!(
                path = %rel_path,
                reason = %reason,
                "census skipped inaccessible file metadata"
            );
            inaccessible_entries.push(CensusInaccessibleEntry {
                path: rel_path,
                entry_kind: CensusEntryKind::File,
                reason,
            });
        }
    }

    true
}

fn check_symlink_entry(
    rel_path: &str,
    abs_path: &Path,
    inaccessible_entries: &mut Vec<CensusInaccessibleEntry>,
) {
    if let Err(err) = fs::metadata(abs_path) {
        let reason = match err.kind() {
            io::ErrorKind::NotFound => CensusInaccessibleReason::BrokenSymlink,
            io::ErrorKind::PermissionDenied => CensusInaccessibleReason::PermissionDenied,
            _ => CensusInaccessibleReason::IoError,
        };
        tracing::warn!(
            path = %rel_path,
            reason = %reason,
            "census skipped inaccessible symlink"
        );
        inaccessible_entries.push(CensusInaccessibleEntry {
            path: rel_path.to_string(),
            entry_kind: CensusEntryKind::Symlink,
            reason,
        });
    }
}

fn maybe_collect_file_types_yaml(
    rel_path: &str,
    abs_path: &Path,
    raw_file_types: &mut BTreeMap<String, String>,
    inaccessible_entries: &mut Vec<CensusInaccessibleEntry>,
) {
    match classify_file_types_file_path(rel_path) {
        PolicyFilePathKind::Direct { .. } => match fs::read_to_string(abs_path) {
            Ok(raw) => {
                raw_file_types.insert(rel_path.to_string(), raw);
            }
            Err(err) => {
                let reason = classify_io_error_reason(&err);
                tracing::warn!(
                    path = %rel_path,
                    reason = %reason,
                    "census skipped unreadable scoped file-types.yaml"
                );
                inaccessible_entries.push(CensusInaccessibleEntry {
                    path: rel_path.to_string(),
                    entry_kind: CensusEntryKind::File,
                    reason,
                });
            }
        },
        PolicyFilePathKind::Nested => {
            tracing::warn!(
                path = %rel_path,
                "Ignoring nested file-types.yaml inside .canons/ subdirectory; move it directly to <scope>/.canons/file-types.yaml"
            );
        }
        PolicyFilePathKind::Other => {}
    }
}

fn record_walk_error(
    root_dir: &Path,
    err: &ignore::Error,
    inaccessible_entries: &mut Vec<CensusInaccessibleEntry>,
) {
    let Some(abs_path) = extract_error_path(err) else {
        tracing::warn!(error = %err, "census encountered traversal error without path");
        return;
    };
    let Some(rel_path) = relative_posix_path(root_dir, abs_path) else {
        return;
    };
    let entry_kind = classify_entry_kind(abs_path);
    let reason = classify_ignore_error_reason(err);
    tracing::warn!(
        path = %rel_path,
        entry_kind = %entry_kind,
        reason = %reason,
        "census skipped inaccessible interior entry"
    );
    inaccessible_entries.push(CensusInaccessibleEntry {
        path: rel_path,
        entry_kind,
        reason,
    });
}

fn extract_error_path(err: &ignore::Error) -> Option<&Path> {
    match err {
        ignore::Error::WithPath { path, .. } => Some(path.as_path()),
        ignore::Error::WithDepth { err, .. } | ignore::Error::WithLineNumber { err, .. } => {
            extract_error_path(err)
        }
        ignore::Error::Loop { child, .. } => Some(child.as_path()),
        ignore::Error::Partial(errs) => errs.iter().find_map(extract_error_path),
        _ => None,
    }
}

fn classify_entry_kind(abs_path: &Path) -> CensusEntryKind {
    match fs::symlink_metadata(abs_path) {
        Ok(meta) => {
            let ft = meta.file_type();
            if ft.is_symlink() {
                CensusEntryKind::Symlink
            } else if ft.is_dir() {
                CensusEntryKind::Directory
            } else if ft.is_file() {
                CensusEntryKind::File
            } else {
                CensusEntryKind::Unknown
            }
        }
        Err(_) => CensusEntryKind::Unknown,
    }
}

pub(super) fn classify_io_error_reason(err: &io::Error) -> CensusInaccessibleReason {
    match err.kind() {
        io::ErrorKind::PermissionDenied => CensusInaccessibleReason::PermissionDenied,
        io::ErrorKind::NotFound => CensusInaccessibleReason::BrokenSymlink,
        _ => CensusInaccessibleReason::IoError,
    }
}

fn classify_ignore_error_reason(err: &ignore::Error) -> CensusInaccessibleReason {
    if let Some(io_err) = err.io_error() {
        return classify_io_error_reason(io_err);
    }
    if let ignore::Error::Partial(errs) = err {
        for inner in errs {
            if let Some(io_err) = inner.io_error() {
                return classify_io_error_reason(io_err);
            }
        }
    }
    CensusInaccessibleReason::IoError
}

fn relative_posix_path(root_dir: &Path, abs_path: &Path) -> Option<String> {
    let rel = abs_path.strip_prefix(root_dir).ok()?;
    let raw = rel.to_string_lossy();
    let normalized = normalize_workspace_path(&raw).ok()?;
    if normalized.is_empty() || normalized == "." {
        None
    } else {
        Some(normalized)
    }
}
