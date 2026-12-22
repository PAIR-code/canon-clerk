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

//! Branch D (`sample`): Deterministic bounded repository sampling stage
//! (`docs/architecture/nodes/sample.md`).

mod weights;

use crate::caseload::{
    Caseload, CaseloadCensus, CaseloadSample, CensusEntry, DEFAULT_SAMPLE_MAX_FILE_CHARS,
    DEFAULT_SAMPLE_MAX_FILES, DEFAULT_SAMPLE_MAX_TOTAL_CHARS, DEFAULT_SAMPLE_SEED,
    SampleDirectoryCoverage, SampleEntry, SampleSkipReason, SampleSkippedEntry, SampleStopReason,
    SampleStrategy,
};
use crate::policy::ContentClass;
use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use weights::rank_candidates;

/// Environment variable overriding the default selected file count cap for `sample`.
pub const ENV_SAMPLE_MAX_FILES: &str = "CANON_CLERK_SAMPLE_MAX_FILES";

/// Environment variable overriding the default per-file UTF-8 character cap for `sample`.
pub const ENV_SAMPLE_MAX_FILE_CHARS: &str = "CANON_CLERK_SAMPLE_MAX_FILE_CHARS";

/// Environment variable overriding the default aggregate UTF-8 character budget for `sample`.
pub const ENV_SAMPLE_MAX_TOTAL_CHARS: &str = "CANON_CLERK_SAMPLE_MAX_TOTAL_CHARS";

/// Environment variable overriding the default deterministic seed string for `sample`.
pub const ENV_SAMPLE_SEED: &str = "CANON_CLERK_SAMPLE_SEED";

/// Environment variable overriding the default weighting strategy for `sample`.
pub const ENV_SAMPLE_STRATEGY: &str = "CANON_CLERK_SAMPLE_STRATEGY";

/// Single-sourced default selected file count cap as a non-zero domain integer (`60`).
#[allow(
    clippy::expect_used,
    reason = "DEFAULT_SAMPLE_MAX_FILES is a non-zero compile-time constant"
)]
pub const DEFAULT_SAMPLE_MAX_FILES_NONZERO: NonZeroUsize =
    NonZeroUsize::new(DEFAULT_SAMPLE_MAX_FILES).expect("default sample max_files is non-zero");

/// Single-sourced default per-file UTF-8 character cap as a non-zero domain integer (`30_000`).
#[allow(
    clippy::expect_used,
    reason = "DEFAULT_SAMPLE_MAX_FILE_CHARS is a non-zero compile-time constant"
)]
pub const DEFAULT_SAMPLE_MAX_FILE_CHARS_NONZERO: NonZeroUsize =
    NonZeroUsize::new(DEFAULT_SAMPLE_MAX_FILE_CHARS)
        .expect("default sample max_file_chars is non-zero");

/// Single-sourced default aggregate character budget as a non-zero domain integer (`400_000`).
#[allow(
    clippy::expect_used,
    reason = "DEFAULT_SAMPLE_MAX_TOTAL_CHARS is a non-zero compile-time constant"
)]
pub const DEFAULT_SAMPLE_MAX_TOTAL_CHARS_NONZERO: NonZeroUsize =
    NonZeroUsize::new(DEFAULT_SAMPLE_MAX_TOTAL_CHARS)
        .expect("default sample max_total_chars is non-zero");

/// Narrow typed configuration options controlling `sample` execution
/// (`docs/architecture/nodes/sample.md` §4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SampleOptions {
    /// Maximum number of text files to select (`>= 1`).
    pub max_files: NonZeroUsize,
    /// Maximum UTF-8 character count for any single selected file (`>= 1`).
    pub max_file_chars: NonZeroUsize,
    /// Maximum aggregate UTF-8 character budget across selected files (`>= 1`).
    pub max_total_chars: NonZeroUsize,
    /// Deterministic non-empty seed string for Efraimidis–Spirakis key derivation.
    pub seed: String,
    /// Deterministic weighting strategy (`blended`, `equal_splits`, `uniform`, or `size_weighted`).
    pub strategy: SampleStrategy,
}

impl Default for SampleOptions {
    fn default() -> Self {
        Self {
            max_files: DEFAULT_SAMPLE_MAX_FILES_NONZERO,
            max_file_chars: DEFAULT_SAMPLE_MAX_FILE_CHARS_NONZERO,
            max_total_chars: DEFAULT_SAMPLE_MAX_TOTAL_CHARS_NONZERO,
            seed: DEFAULT_SAMPLE_SEED.to_string(),
            strategy: SampleStrategy::default(),
        }
    }
}

/// Domain error returned by [`execute_sample_on_disk`] and sample option resolvers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SampleError {
    /// Upstream `.census` namespace is missing on the incoming `Caseload`.
    MissingCensus,
    /// Target root directory does not exist or cannot be opened/read.
    MissingOrUnreadableRoot {
        /// Target path supplied by the caller.
        path: PathBuf,
        /// Underlying OS error description.
        message: String,
    },
    /// Target root path exists but is not a directory.
    NotADirectory {
        /// Target path supplied by the caller.
        path: PathBuf,
    },
    /// A `--sample-max-files` / `--sample-max-total-chars` flag or env var was zero or unparseable.
    InvalidBound {
        /// CLI flag or environment variable name.
        name: &'static str,
        /// Invalid supplied value.
        value: String,
    },
    /// A `--sample-seed` flag or env var was empty or whitespace-only.
    EmptySeed {
        /// CLI flag or environment variable name.
        name: &'static str,
    },
    /// A `--sample-strategy` flag or env var did not match a supported weighting strategy.
    InvalidStrategy {
        /// CLI flag or environment variable name.
        name: &'static str,
        /// Invalid supplied value.
        value: String,
    },
}

impl fmt::Display for SampleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingCensus => write!(
                f,
                "Cannot execute `sample` without an upstream `.census` inventory. Run `canon-clerk census` first or omit `--caseload` to run the full `{{census, sample}}` closure."
            ),
            Self::MissingOrUnreadableRoot { path, message } => write!(
                f,
                "Cannot read sample target directory `{}` ({message}). Verify the path exists and you have read/execute permissions, or pass an explicit directory path.",
                path.display()
            ),
            Self::NotADirectory { path } => write!(
                f,
                "Sample target `{}` is not a directory. Pass a directory path (or omit the path to sample the current directory).",
                path.display()
            ),
            Self::InvalidBound { name, value } => write!(
                f,
                "Invalid `{name}` value `{value}`: expected a positive integer >= 1. Set `{name}` to a positive integer (for example, `export {name}=50`) or unset `{name}` to use the default."
            ),
            Self::EmptySeed { name } => write!(
                f,
                "Invalid `{name}` value: seed must be a non-empty string (for example, `--sample-seed default` or `--sample-seed pass-2`)."
            ),
            Self::InvalidStrategy { name, value } => write!(
                f,
                "Invalid `{name}` value `{value}`: expected one of `blended`, `equal-splits`, `uniform`, or `size-weighted` (for example, `--sample-strategy blended` or `unset {name}`)."
            ),
        }
    }
}

impl std::error::Error for SampleError {}

/// Resolves the effective `max_files` cap following `CLI flag > env var > single-sourced core default`.
///
/// - When `cli_override` is `None`, falls back to `env_raw`.
/// - When `env_raw` is `None` or blank/whitespace-only, falls back to [`DEFAULT_SAMPLE_MAX_FILES_NONZERO`].
///
/// # Errors
///
/// Returns [`SampleError::InvalidBound`] if `cli_override` is `None` and `env_raw` is non-empty
/// and cannot be parsed as a positive integer `>= 1`.
pub fn resolve_sample_max_files(
    cli_override: Option<NonZeroUsize>,
    env_raw: Option<&str>,
) -> Result<NonZeroUsize, SampleError> {
    if let Some(value) = cli_override {
        return Ok(value);
    }
    if let Some(raw) = env_raw.map(str::trim).filter(|s| !s.is_empty()) {
        return parse_positive_bound(ENV_SAMPLE_MAX_FILES, raw);
    }
    Ok(DEFAULT_SAMPLE_MAX_FILES_NONZERO)
}

/// Resolves the effective `max_file_chars` per-file cap following `CLI flag > env var > single-sourced core default`.
///
/// - When `cli_override` is `None`, falls back to `env_raw`.
/// - When `env_raw` is `None` or blank/whitespace-only, falls back to [`DEFAULT_SAMPLE_MAX_FILE_CHARS_NONZERO`].
///
/// # Errors
///
/// Returns [`SampleError::InvalidBound`] if `cli_override` is `None` and `env_raw` is non-empty
/// and cannot be parsed as a positive integer `>= 1`.
pub fn resolve_sample_max_file_chars(
    cli_override: Option<NonZeroUsize>,
    env_raw: Option<&str>,
) -> Result<NonZeroUsize, SampleError> {
    if let Some(value) = cli_override {
        return Ok(value);
    }
    if let Some(raw) = env_raw.map(str::trim).filter(|s| !s.is_empty()) {
        return parse_positive_bound(ENV_SAMPLE_MAX_FILE_CHARS, raw);
    }
    Ok(DEFAULT_SAMPLE_MAX_FILE_CHARS_NONZERO)
}

/// Resolves the effective weighting strategy following `CLI flag > env var > single-sourced core default`.
///
/// - When `cli_override` is `None`, falls back to `env_raw` (accepting kebab-case or snake_case names).
/// - When `env_raw` is `None` or blank/whitespace-only, falls back to [`SampleStrategy::Blended`].
///
/// # Errors
///
/// Returns [`SampleError::InvalidStrategy`] if `cli_override` is `None` and `env_raw` is non-empty
/// and does not match a known [`SampleStrategy`].
pub fn resolve_sample_strategy(
    cli_override: Option<SampleStrategy>,
    env_raw: Option<&str>,
) -> Result<SampleStrategy, SampleError> {
    if let Some(strategy) = cli_override {
        return Ok(strategy);
    }
    if let Some(raw) = env_raw.map(str::trim).filter(|s| !s.is_empty()) {
        return match raw.to_ascii_lowercase().as_str() {
            "blended" => Ok(SampleStrategy::Blended),
            "equal-splits" | "equal_splits" => Ok(SampleStrategy::EqualSplits),
            "uniform" => Ok(SampleStrategy::Uniform),
            "size-weighted" | "size_weighted" => Ok(SampleStrategy::SizeWeighted),
            _ => Err(SampleError::InvalidStrategy {
                name: ENV_SAMPLE_STRATEGY,
                value: raw.to_string(),
            }),
        };
    }
    Ok(SampleStrategy::default())
}

/// Resolves the effective `max_total_chars` budget following `CLI flag > env var > single-sourced core default`.
///
/// - When `cli_override` is `None`, falls back to `env_raw`.
/// - When `env_raw` is `None` or blank/whitespace-only, falls back to [`DEFAULT_SAMPLE_MAX_TOTAL_CHARS_NONZERO`].
///
/// # Errors
///
/// Returns [`SampleError::InvalidBound`] if `cli_override` is `None` and `env_raw` is non-empty
/// and cannot be parsed as a positive integer `>= 1`.
pub fn resolve_sample_max_total_chars(
    cli_override: Option<NonZeroUsize>,
    env_raw: Option<&str>,
) -> Result<NonZeroUsize, SampleError> {
    if let Some(value) = cli_override {
        return Ok(value);
    }
    if let Some(raw) = env_raw.map(str::trim).filter(|s| !s.is_empty()) {
        return parse_positive_bound(ENV_SAMPLE_MAX_TOTAL_CHARS, raw);
    }
    Ok(DEFAULT_SAMPLE_MAX_TOTAL_CHARS_NONZERO)
}

/// Resolves the effective sampling seed following `CLI flag > env var > single-sourced core default`.
///
/// - When `cli_override` is `Some(raw)`, validates that `raw` is non-empty after trimming.
/// - When `cli_override` is `None`, falls back to `env_raw` (ignoring unset or whitespace-only values)
///   and then [`DEFAULT_SAMPLE_SEED`].
///
/// # Errors
///
/// Returns [`SampleError::EmptySeed`] if `cli_override` is explicitly supplied as empty/whitespace-only.
pub fn resolve_sample_seed(
    cli_override: Option<&str>,
    env_raw: Option<&str>,
) -> Result<String, SampleError> {
    if let Some(raw) = cli_override {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(SampleError::EmptySeed {
                name: "--sample-seed",
            });
        }
        return Ok(trimmed.to_string());
    }
    if let Some(raw) = env_raw.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(raw.to_string());
    }
    Ok(DEFAULT_SAMPLE_SEED.to_string())
}

fn parse_positive_bound(name: &'static str, raw: &str) -> Result<NonZeroUsize, SampleError> {
    raw.parse::<usize>()
        .ok()
        .and_then(NonZeroUsize::new)
        .ok_or_else(|| SampleError::InvalidBound {
            name,
            value: raw.to_string(),
        })
}

/// Executes Branch D (`sample`) over `caseload.census` against `root_dir`, enriching `.sample`
/// on `caseload` without mutating any pre-existing namespaces.
///
/// # Errors
///
/// Returns [`SampleError::MissingCensus`] when `caseload.census` is `None`,
/// [`SampleError::EmptySeed`] when `options.seed` is blank, or
/// [`SampleError::MissingOrUnreadableRoot`] / [`SampleError::NotADirectory`] when `root_dir`
/// cannot be read.
pub fn execute_sample_on_disk(
    caseload: &Caseload,
    root_dir: &Path,
    options: &SampleOptions,
) -> Result<Caseload, SampleError> {
    let census = caseload.census.as_ref().ok_or(SampleError::MissingCensus)?;
    if options.seed.trim().is_empty() {
        return Err(SampleError::EmptySeed {
            name: "--sample-seed",
        });
    }
    validate_target_root(root_dir)?;

    let sample = sample_from_census(census, root_dir, options);
    Ok(caseload.clone().with_sample(sample))
}

fn validate_target_root(root_dir: &Path) -> Result<(), SampleError> {
    let meta = fs::metadata(root_dir).map_err(|err| SampleError::MissingOrUnreadableRoot {
        path: root_dir.to_path_buf(),
        message: err.to_string(),
    })?;
    if !meta.is_dir() {
        return Err(SampleError::NotADirectory {
            path: root_dir.to_path_buf(),
        });
    }
    fs::read_dir(root_dir).map_err(|err| SampleError::MissingOrUnreadableRoot {
        path: root_dir.to_path_buf(),
        message: err.to_string(),
    })?;
    Ok(())
}

struct PartitionedCensus<'a> {
    eligible: Vec<&'a CensusEntry>,
    excluded_binary_files: usize,
    coverage_map: BTreeMap<String, SampleDirectoryCoverage>,
}

fn partition_census_entries(census: &CaseloadCensus) -> PartitionedCensus<'_> {
    let mut eligible: Vec<&CensusEntry> = Vec::new();
    let mut excluded_binary_files: usize = 0;
    let mut coverage_map: BTreeMap<String, SampleDirectoryCoverage> = BTreeMap::new();

    for entry in &census.entries {
        match entry.content_class {
            ContentClass::Text => {
                eligible.push(entry);
                let dir = top_level_directory(&entry.path).to_string();
                let cov =
                    coverage_map
                        .entry(dir.clone())
                        .or_insert_with(|| SampleDirectoryCoverage {
                            directory: dir,
                            eligible_text_files: 0,
                            sampled_files: 0,
                            sampled_chars: 0,
                            sampled_estimated_tokens: 0,
                        });
                cov.eligible_text_files += 1;
            }
            ContentClass::Binary => {
                excluded_binary_files += 1;
            }
        }
    }

    PartitionedCensus {
        eligible,
        excluded_binary_files,
        coverage_map,
    }
}

fn sample_from_census(
    census: &CaseloadCensus,
    root_dir: &Path,
    options: &SampleOptions,
) -> CaseloadSample {
    let PartitionedCensus {
        eligible,
        excluded_binary_files,
        mut coverage_map,
    } = partition_census_entries(census);

    let eligible_text_files = eligible.len();
    let max_files_limit = options.max_files.get();
    let max_file_chars_limit = options.max_file_chars.get();
    let max_total_chars_limit = options.max_total_chars.get();
    let per_file_cap = max_file_chars_limit.min(max_total_chars_limit);
    let ranked = rank_candidates(&eligible, &options.seed, options.strategy, per_file_cap);

    let mut entries: Vec<SampleEntry> = Vec::new();
    let mut skipped_entries: Vec<SampleSkippedEntry> = Vec::new();
    let mut remaining_chars = max_total_chars_limit;
    let mut sampled_bytes: u64 = 0;
    let mut sampled_chars: usize = 0;
    let mut sampled_estimated_tokens: u64 = 0;
    let mut hit_max_files = false;
    let mut hit_char_budget = false;
    let mut oversized_seen = false;

    for candidate in &ranked {
        if entries.len() >= max_files_limit {
            hit_max_files = true;
            break;
        }
        if remaining_chars == 0 {
            hit_char_budget = true;
            break;
        }

        // Zero-open pre-checks using UTF-8 bounds (chars <= bytes <= chars * 4):
        // 1) Individually exceeds per-file cap -> record as oversized and continue.
        if candidate.entry.bytes > (per_file_cap as u64).saturating_mul(4) {
            oversized_seen = true;
            skipped_entries.push(SampleSkippedEntry {
                path: candidate.entry.path.clone(),
                reason: SampleSkipReason::Oversized,
            });
            continue;
        }
        // 2) Guaranteed within per-file cap yet exceeds remaining_chars -> stop cleanly.
        if !entries.is_empty()
            && candidate.entry.bytes <= per_file_cap as u64
            && candidate.entry.bytes > (remaining_chars as u64).saturating_mul(4)
        {
            hit_char_budget = true;
            break;
        }

        let file_path = root_dir.join(&candidate.entry.path);
        match read_bounded_utf8_file(&file_path, per_file_cap) {
            Ok(metrics) if metrics.chars > remaining_chars => {
                hit_char_budget = true;
                break;
            }
            Ok(metrics) => {
                let rank = entries.len() + 1;
                remaining_chars -= metrics.chars;
                sampled_bytes = sampled_bytes.saturating_add(metrics.bytes);
                sampled_chars = sampled_chars.saturating_add(metrics.chars);
                sampled_estimated_tokens =
                    sampled_estimated_tokens.saturating_add(metrics.estimated_tokens);
                update_directory_coverage(&mut coverage_map, &candidate.entry.path, &metrics);
                entries.push(build_sample_entry(candidate, &metrics, rank));
            }
            Err(reason) => {
                oversized_seen |= reason == SampleSkipReason::Oversized;
                skipped_entries.push(SampleSkippedEntry {
                    path: candidate.entry.path.clone(),
                    reason,
                });
            }
        }
    }

    let stop_reason = if hit_max_files {
        SampleStopReason::MaxFiles
    } else if hit_char_budget || oversized_seen {
        SampleStopReason::MaxTotalChars
    } else {
        SampleStopReason::Exhausted
    };

    entries.sort_by(|a, b| a.path.cmp(&b.path));
    skipped_entries.sort_by(|a, b| a.path.cmp(&b.path));
    let directory_coverage: Vec<SampleDirectoryCoverage> = coverage_map.into_values().collect();
    let sampled_files = entries.len();

    CaseloadSample {
        strategy: options.strategy,
        seed: options.seed.clone(),
        max_files_limit,
        max_file_chars_limit,
        max_total_chars_limit,
        stop_reason,
        census_truncated: census.truncated,
        eligible_text_files,
        excluded_binary_files,
        sampled_files,
        sampled_bytes,
        sampled_chars,
        sampled_estimated_tokens,
        entries,
        directory_coverage,
        skipped_entries,
    }
}

struct ReadFileMetrics {
    bytes: u64,
    chars: usize,
    estimated_tokens: u64,
}

fn read_bounded_utf8_file(
    path: &Path,
    max_chars: usize,
) -> Result<ReadFileMetrics, SampleSkipReason> {
    let file = File::open(path).map_err(map_io_error)?;
    let max_bytes = max_chars.saturating_mul(4).saturating_add(1);
    let mut buf = Vec::new();
    file.take(max_bytes as u64)
        .read_to_end(&mut buf)
        .map_err(map_io_error)?;

    if buf.len() >= max_bytes {
        return Err(SampleSkipReason::Oversized);
    }

    let text = std::str::from_utf8(&buf).map_err(|_| SampleSkipReason::NonUtf8)?;
    let chars = text.chars().count();
    if chars > max_chars {
        return Err(SampleSkipReason::Oversized);
    }
    let bytes = buf.len() as u64;
    Ok(ReadFileMetrics {
        bytes,
        chars,
        estimated_tokens: bytes / 4,
    })
}

fn map_io_error(err: io::Error) -> SampleSkipReason {
    match err.kind() {
        io::ErrorKind::PermissionDenied => SampleSkipReason::PermissionDenied,
        io::ErrorKind::NotFound => SampleSkipReason::NotFound,
        _ => SampleSkipReason::IoError,
    }
}

fn build_sample_entry(
    candidate: &weights::RankedCandidate<'_>,
    metrics: &ReadFileMetrics,
    rank: usize,
) -> SampleEntry {
    SampleEntry {
        path: candidate.entry.path.clone(),
        bytes: metrics.bytes,
        chars: metrics.chars,
        estimated_tokens: metrics.estimated_tokens,
        content_class: ContentClass::Text,
        file_types: candidate.entry.file_types.clone(),
        weight: candidate.weight,
        rank,
    }
}

fn update_directory_coverage(
    coverage_map: &mut BTreeMap<String, SampleDirectoryCoverage>,
    path: &str,
    metrics: &ReadFileMetrics,
) {
    let dir = top_level_directory(path);
    if let Some(cov) = coverage_map.get_mut(dir) {
        cov.sampled_files += 1;
        cov.sampled_chars = cov.sampled_chars.saturating_add(metrics.chars);
        cov.sampled_estimated_tokens = cov
            .sampled_estimated_tokens
            .saturating_add(metrics.estimated_tokens);
    }
}

fn top_level_directory(path: &str) -> &str {
    path.split_once('/').map_or(".", |(dir, _)| dir)
}

#[cfg(test)]
mod tests;
