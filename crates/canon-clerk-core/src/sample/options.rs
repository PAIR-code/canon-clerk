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

//! Narrow typed configuration options, error types, and env/CLI resolvers for `sample`.

use crate::caseload::{
    DEFAULT_SAMPLE_MAX_FILE_CHARS, DEFAULT_SAMPLE_MAX_FILES, DEFAULT_SAMPLE_MAX_TOTAL_CHARS,
    DEFAULT_SAMPLE_SEED, SampleStrategy,
};
use std::fmt;
use std::num::NonZeroUsize;
use std::path::PathBuf;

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

/// Domain error returned by [`super::execute_sample_on_disk`] and sample option resolvers.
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
    /// A `--sample-max-files` / `--sample-max-file-chars` / `--sample-max-total-chars` flag or env var was zero or unparseable.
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
