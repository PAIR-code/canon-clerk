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

//! Branch D (`sample`): Deterministic bounded repository sample schema on `Caseload`
//! (`docs/architecture/nodes/sample.md` §3).

use crate::policy::ContentClass;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Default maximum number of text files selected by `sample`.
pub const DEFAULT_SAMPLE_MAX_FILES: usize = 60;

/// Default maximum UTF-8 character count for any single file selected by `sample`.
pub const DEFAULT_SAMPLE_MAX_FILE_CHARS: usize = 30_000;

/// Default maximum aggregate UTF-8 character budget selected by `sample`.
pub const DEFAULT_SAMPLE_MAX_TOTAL_CHARS: usize = 400_000;

/// Default deterministic seed string for `sample`.
pub const DEFAULT_SAMPLE_SEED: &str = "default";

/// Deterministic weighting strategy controlling how candidate files are weighted prior to
/// Efraimidis–Spirakis selection (`docs/architecture/nodes/sample.md` §4).
#[derive(
    Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
#[serde(rename_all = "snake_case")]
pub enum SampleStrategy {
    /// Convex blend of equal-splits (per-stirpes), uniform (per-capita), and capped size-weighted (pro-rata).
    #[default]
    Blended,
    /// Hierarchical Equal-Splits Weighting with sibling-file bucketing (per-stirpes).
    EqualSplits,
    /// Equal weight per eligible file (per-capita).
    Uniform,
    /// Weight proportional to capped file byte size (pro-rata).
    SizeWeighted,
}

impl SampleStrategy {
    /// Returns the canonical snake_case wire representation.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Blended => "blended",
            Self::EqualSplits => "equal_splits",
            Self::Uniform => "uniform",
            Self::SizeWeighted => "size_weighted",
        }
    }
}

impl fmt::Display for SampleStrategy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Reason why deterministic selection terminated in [`CaseloadSample::stop_reason`].
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum SampleStopReason {
    /// Every readable eligible text file in `.census` was sampled without a budget cap blocking any candidate.
    Exhausted,
    /// Selection stopped upon reaching `max_files_limit` with eligible candidates remaining.
    MaxFiles,
    /// At least one eligible candidate was skipped as oversized and no further candidates fit within `max_total_chars_limit`.
    MaxTotalChars,
}

impl SampleStopReason {
    /// Returns the canonical snake_case wire representation.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Exhausted => "exhausted",
            Self::MaxFiles => "max_files",
            Self::MaxTotalChars => "max_total_chars",
        }
    }
}

impl fmt::Display for SampleStopReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Portable, locale-independent reason an eligible candidate was skipped during `sample`.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum SampleSkipReason {
    /// Candidate exceeded the remaining character budget.
    Oversized,
    /// Operating system denied read access (`EACCES` / `EPERM`).
    PermissionDenied,
    /// File listed in `.census` no longer existed on disk during lazy read verification.
    NotFound,
    /// File classified zero-open as text contained invalid UTF-8 bytes.
    NonUtf8,
    /// Non-permission filesystem I/O failure during lazy read verification.
    IoError,
}

impl SampleSkipReason {
    /// Returns the canonical snake_case wire representation.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Oversized => "oversized",
            Self::PermissionDenied => "permission_denied",
            Self::NotFound => "not_found",
            Self::NonUtf8 => "non_utf8",
            Self::IoError => "io_error",
        }
    }
}

impl fmt::Display for SampleSkipReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Selected text file entry recorded in [`CaseloadSample::entries`].
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SampleEntry {
    /// Normalized UTF-8 POSIX path relative to the target root.
    pub path: String,
    /// File size in bytes read from disk.
    pub bytes: u64,
    /// Exact UTF-8 Unicode scalar character count read from disk (characters).
    pub chars: usize,
    /// Deterministic token estimate in tokens (`bytes / 4`).
    pub estimated_tokens: u64,
    /// Content classification (`"text"`).
    pub content_class: ContentClass,
    /// Canonical `file-type:` slugs carried forward from `.census`, sorted lexicographically (`[]` if unrecognized).
    #[serde(default)]
    pub file_types: Vec<String>,
    /// Hierarchical Equal-Splits weight in `(0.0, 1.0]` computed over the eligible text tree.
    pub weight: f64,
    /// 1-based selection rank in descending Efraimidis–Spirakis key order.
    pub rank: usize,
}

impl PartialEq for SampleEntry {
    fn eq(&self, other: &Self) -> bool {
        let self_weight_bits = if self.weight == 0.0 {
            0.0_f64.to_bits()
        } else {
            self.weight.to_bits()
        };
        let other_weight_bits = if other.weight == 0.0 {
            0.0_f64.to_bits()
        } else {
            other.weight.to_bits()
        };
        self.path == other.path
            && self.bytes == other.bytes
            && self.chars == other.chars
            && self.estimated_tokens == other.estimated_tokens
            && self.content_class == other.content_class
            && self.file_types == other.file_types
            && self_weight_bits == other_weight_bits
            && self.rank == other.rank
    }
}

impl Eq for SampleEntry {}

/// Top-level directory coverage rollup recorded in [`CaseloadSample::directory_coverage`].
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SampleDirectoryCoverage {
    /// Top-level directory segment name, or `"."` for files directly under the target root.
    pub directory: String,
    /// Total eligible `"text"` entries under this top-level directory (files).
    pub eligible_text_files: usize,
    /// Number of selected entries under this top-level directory (files).
    pub sampled_files: usize,
    /// Aggregate UTF-8 character count across selected entries in this directory (characters).
    pub sampled_chars: usize,
    /// Aggregate estimated token count across selected entries in this directory (tokens).
    pub sampled_estimated_tokens: u64,
}

/// Candidate skipped during budget enforcement or lazy read verification in [`CaseloadSample::skipped_entries`].
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SampleSkippedEntry {
    /// Normalized UTF-8 POSIX path relative to the target root.
    pub path: String,
    /// Portable, locale-independent classification of why the candidate was skipped.
    pub reason: SampleSkipReason,
}

/// `.sample`: Deterministic bounded repository sample, directory coverage, and provenance.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CaseloadSample {
    /// Effective deterministic weighting strategy (`"blended"`, `"equal_splits"`, `"uniform"`, or `"size_weighted"`).
    #[serde(default)]
    pub strategy: SampleStrategy,
    /// Effective deterministic sampling seed string.
    pub seed: String,
    /// Effective selected file count cap (files).
    pub max_files_limit: usize,
    /// Effective per-file UTF-8 character cap (characters).
    pub max_file_chars_limit: usize,
    /// Effective aggregate UTF-8 character budget (characters).
    pub max_total_chars_limit: usize,
    /// Reason selection terminated (`"exhausted"`, `"max_files"`, or `"max_total_chars"`).
    pub stop_reason: SampleStopReason,
    /// `true` when upstream `.census` hit `--census-max-files` truncation; `false` otherwise.
    pub census_truncated: bool,
    /// Count of `"text"` entries in `.census.entries` eligible for sampling (files).
    pub eligible_text_files: usize,
    /// Count of `"binary"` entries in `.census.entries` excluded from text sampling (files).
    pub excluded_binary_files: usize,
    /// Count of selected entries in `entries` (files).
    pub sampled_files: usize,
    /// Aggregate size in bytes across selected entries.
    pub sampled_bytes: u64,
    /// Aggregate UTF-8 character count across selected entries (characters).
    pub sampled_chars: usize,
    /// Aggregate estimated token count across selected entries (tokens).
    pub sampled_estimated_tokens: u64,
    /// Selected text files sorted lexicographically by `path` (preserving selection order in `rank`).
    #[serde(default)]
    pub entries: Vec<SampleEntry>,
    /// Top-level directory coverage rollups sorted lexicographically by `directory`.
    #[serde(default)]
    pub directory_coverage: Vec<SampleDirectoryCoverage>,
    /// Skipped eligible candidates sorted lexicographically by `path`.
    #[serde(default)]
    pub skipped_entries: Vec<SampleSkippedEntry>,
}
