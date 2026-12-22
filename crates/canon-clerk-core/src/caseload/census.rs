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

//! Branch D (`census`): Deterministic repository inventory schema on `Caseload`
//! (`docs/architecture/nodes/census.md` §3).

use crate::policy::ContentClass;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Default maximum number of file entries inventoried by `census` before deterministic truncation.
pub const DEFAULT_CENSUS_MAX_FILES: usize = 100_000;

/// Kind of filesystem entry recorded in [`CaseloadCensus::inaccessible_entries`].
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum CensusEntryKind {
    /// Regular file entry.
    File,
    /// Directory entry.
    Directory,
    /// Symbolic link entry.
    Symlink,
    /// Entry whose filesystem kind could not be determined.
    Unknown,
}

impl CensusEntryKind {
    /// Returns the canonical snake_case wire representation.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Directory => "directory",
            Self::Symlink => "symlink",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for CensusEntryKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Portable, locale-independent reason an interior entry was skipped during `census`.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum CensusInaccessibleReason {
    /// Operating system denied access (`EACCES` / `EPERM`).
    PermissionDenied,
    /// Symbolic link target does not exist.
    BrokenSymlink,
    /// Non-permission filesystem I/O failure.
    IoError,
}

impl CensusInaccessibleReason {
    /// Returns the canonical snake_case wire representation.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PermissionDenied => "permission_denied",
            Self::BrokenSymlink => "broken_symlink",
            Self::IoError => "io_error",
        }
    }
}

impl fmt::Display for CensusInaccessibleReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Factual inventory record for a single regular file discovered by `census`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CensusEntry {
    /// Normalized UTF-8 POSIX path relative to the target root.
    pub path: String,
    /// File size in bytes from filesystem metadata.
    pub bytes: u64,
    /// Deterministic token estimate in tokens (`bytes / 4`) for `ContentClass::Text`, or `None`
    /// (serialized as `null`) for `ContentClass::Binary` where token estimation is inapplicable.
    #[serde(default)]
    pub estimated_tokens: Option<u64>,
    /// Content classification (`"text"` or `"binary"`).
    pub content_class: ContentClass,
    /// Canonical `file-type:` slugs matched for this entry, sorted lexicographically (`[]` if unrecognized).
    #[serde(default)]
    pub file_types: Vec<String>,
    /// Extracted `#!` interpreter basename when an ambiguous text file starts with a shebang, or `None` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shebang: Option<String>,
}

/// Top-level directory summary partitioned by `content_class` from [`CaseloadCensus::entries`].
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CensusDirectoryRollup {
    /// Top-level directory segment name, or `"."` for files directly under the target root.
    pub directory: String,
    /// Number of `"text"` file entries under this top-level directory (files).
    pub text_files: usize,
    /// Aggregate size in bytes across `"text"` entries in this rollup.
    pub text_bytes: u64,
    /// Aggregate estimated token count in tokens across `"text"` entries in this rollup.
    pub estimated_text_tokens: u64,
    /// Distribution of matched canonical `file-type:` slugs across `"text"` entries in lexicographical slug order.
    #[serde(default)]
    pub text_file_type_counts: BTreeMap<String, usize>,
    /// Number of `"binary"` file entries under this top-level directory (files).
    pub binary_files: usize,
    /// Aggregate size in bytes across `"binary"` entries in this rollup.
    pub binary_bytes: u64,
    /// Distribution of matched canonical `file-type:` slugs across `"binary"` entries in lexicographical slug order.
    #[serde(default)]
    pub binary_file_type_counts: BTreeMap<String, usize>,
}

/// Record of an interior entry skipped during `census` due to permissions, broken symlink, or I/O error.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CensusInaccessibleEntry {
    /// Normalized UTF-8 POSIX path relative to the target root.
    pub path: String,
    /// Kind of skipped filesystem entry.
    pub entry_kind: CensusEntryKind,
    /// Portable, locale-independent classification of the access failure.
    pub reason: CensusInaccessibleReason,
}

/// `.census`: Deterministic repository directory-tree inventory, rollups, and provenance.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CaseloadCensus {
    /// Lexicographically sorted workspace-relative POSIX paths of direct `<scope>/.canons/file-types.yaml` files loaded (`[]` when none exist).
    #[serde(default)]
    pub file_type_files: Vec<String>,
    /// `true` when no root `.gitignore` existed and the fallback prune list was active; `false` otherwise.
    pub fallback_prune_applied: bool,
    /// Effective total entry count cap applied during traversal (files).
    pub max_files_limit: usize,
    /// Effective traversal depth cap when configured, or `None` when unbounded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_depth_limit: Option<usize>,
    /// `true` when traversal stopped early upon hitting `max_files_limit`; `false` otherwise.
    pub truncated: bool,
    /// Total number of inventoried file entries in `entries` (`text_files + binary_files`).
    pub total_files: usize,
    /// Aggregate size in bytes across all entries in `entries` (`text_bytes + binary_bytes`).
    pub total_bytes: u64,
    /// Total number of `"text"` file entries in `entries` (files).
    pub text_files: usize,
    /// Aggregate size in bytes across `"text"` entries in `entries`.
    pub text_bytes: u64,
    /// Aggregate estimated token count in tokens across `"text"` entries in `entries`.
    pub estimated_text_tokens: u64,
    /// Total number of `"binary"` file entries in `entries` (files).
    pub binary_files: usize,
    /// Aggregate size in bytes across `"binary"` entries in `entries`.
    pub binary_bytes: u64,
    /// Flat file inventory sorted lexicographically by `path`.
    #[serde(default)]
    pub entries: Vec<CensusEntry>,
    /// Top-level directory rollups sorted lexicographically by `directory`.
    #[serde(default)]
    pub directory_rollups: Vec<CensusDirectoryRollup>,
    /// Interior inaccessible entries skipped during traversal, sorted lexicographically by `path`.
    #[serde(default)]
    pub inaccessible_entries: Vec<CensusInaccessibleEntry>,
}
