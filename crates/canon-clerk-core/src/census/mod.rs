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

//! Branch D (`census`): Deterministic repository inventory stage
//! (`docs/architecture/nodes/census.md`).

mod classify;
#[cfg(test)]
mod tests;
mod walk;

use crate::caseload::{Caseload, CaseloadCensus, DEFAULT_CENSUS_MAX_FILES};
use crate::policy::{PolicyError, WorkspaceFileTypeRegistry};
use std::fmt;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

/// Environment variable overriding the default entry-count safety cap for `census`.
pub const ENV_CENSUS_MAX_FILES: &str = "CANON_CLERK_CENSUS_MAX_FILES";

/// Environment variable setting an optional maximum traversal depth for `census`.
pub const ENV_CENSUS_MAX_DEPTH: &str = "CANON_CLERK_CENSUS_MAX_DEPTH";

/// Single-sourced default entry-count safety cap as a non-zero domain integer (`100_000`).
#[allow(
    clippy::expect_used,
    reason = "DEFAULT_CENSUS_MAX_FILES is a non-zero compile-time constant"
)]
pub const DEFAULT_CENSUS_MAX_FILES_NONZERO: NonZeroUsize =
    NonZeroUsize::new(DEFAULT_CENSUS_MAX_FILES).expect("default max_files is non-zero");

/// Narrow typed configuration options controlling `census` execution
/// (`docs/architecture/nodes/census.md` §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CensusOptions {
    /// Deterministic cap on inventoried file entries (`>= 1`).
    pub max_files: NonZeroUsize,
    /// Optional maximum directory traversal depth (`>= 1`), or `None` when unbounded.
    pub max_depth: Option<NonZeroUsize>,
}

impl Default for CensusOptions {
    fn default() -> Self {
        Self {
            max_files: DEFAULT_CENSUS_MAX_FILES_NONZERO,
            max_depth: None,
        }
    }
}

/// Domain error returned by [`execute_census_on_disk`] and census bound resolvers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CensusError {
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
    /// A `--census-max-files` / `--census-max-depth` flag or env var was zero or unparseable.
    InvalidBound {
        /// CLI flag or environment variable name.
        name: &'static str,
        /// Invalid supplied value.
        value: String,
    },
    /// Workspace `<scope>/.canons/file-types.yaml` validation error.
    Policy(PolicyError),
}

impl fmt::Display for CensusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingOrUnreadableRoot { path, message } => write!(
                f,
                "Cannot read census target directory `{}` ({message}). Verify the path exists and you have read/execute permissions, or pass an explicit directory path.",
                path.display()
            ),
            Self::NotADirectory { path } => write!(
                f,
                "Census target `{}` is not a directory. Pass a directory path (or omit the path to inventory the current directory).",
                path.display()
            ),
            Self::InvalidBound { name, value } => write!(
                f,
                "Invalid `{name}` value `{value}`: expected a positive integer >= 1."
            ),
            Self::Policy(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for CensusError {}

/// Resolves the effective `max_files` cap following `CLI flag > env var > single-sourced core default`.
///
/// - When `cli_override` is `None`, falls back to `env_raw`.
/// - When `env_raw` is `None` or blank/whitespace-only, falls back to [`DEFAULT_CENSUS_MAX_FILES_NONZERO`].
///
/// # Errors
///
/// Returns [`CensusError::InvalidBound`] if `cli_override` is `None` and `env_raw` is non-empty
/// and cannot be parsed as a positive integer `>= 1`.
pub fn resolve_census_max_files(
    cli_override: Option<NonZeroUsize>,
    env_raw: Option<&str>,
) -> Result<NonZeroUsize, CensusError> {
    if let Some(value) = cli_override {
        return Ok(value);
    }
    if let Some(raw) = env_raw.map(str::trim).filter(|s| !s.is_empty()) {
        return parse_positive_bound(ENV_CENSUS_MAX_FILES, raw);
    }
    Ok(DEFAULT_CENSUS_MAX_FILES_NONZERO)
}

/// Resolves the optional `max_depth` cap following `CLI flag > env var > unbounded`.
///
/// - When `cli_override` is `None`, falls back to `env_raw`.
/// - Returns `Ok(None)` when both `cli_override` and `env_raw` are omitted (or `env_raw` is blank),
///   indicating unbounded traversal depth.
///
/// # Errors
///
/// Returns [`CensusError::InvalidBound`] if `cli_override` is `None` and `env_raw` is non-empty
/// and cannot be parsed as a positive integer `>= 1`.
pub fn resolve_census_max_depth(
    cli_override: Option<NonZeroUsize>,
    env_raw: Option<&str>,
) -> Result<Option<NonZeroUsize>, CensusError> {
    if let Some(value) = cli_override {
        return Ok(Some(value));
    }
    if let Some(raw) = env_raw.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(Some(parse_positive_bound(ENV_CENSUS_MAX_DEPTH, raw)?));
    }
    Ok(None)
}

fn parse_positive_bound(name: &'static str, raw: &str) -> Result<NonZeroUsize, CensusError> {
    let parsed = raw
        .parse::<usize>()
        .ok()
        .and_then(NonZeroUsize::new)
        .ok_or_else(|| CensusError::InvalidBound {
            name,
            value: raw.to_string(),
        })?;
    Ok(parsed)
}

/// Executes Branch D (`census`) against `root_dir`, enriching `.census` on `caseload` without
/// mutating any pre-existing namespaces.
///
/// # Errors
///
/// Returns [`CensusError::MissingOrUnreadableRoot`] or [`CensusError::NotADirectory`] when
/// `root_dir` cannot be traversed, or [`CensusError::Policy`] when a discovered
/// `<scope>/.canons/file-types.yaml` catalog is malformed.
pub fn execute_census_on_disk(
    caseload: &Caseload,
    root_dir: &Path,
    options: &CensusOptions,
) -> Result<Caseload, CensusError> {
    let mut walk_output = walk::walk_target_tree(root_dir, options)?;
    let registry = WorkspaceFileTypeRegistry::compile(&walk_output.raw_file_types)
        .map_err(CensusError::Policy)?;
    let file_type_files: Vec<String> = registry
        .file_type_files()
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();

    let inventory = classify::classify_and_rollup(
        walk_output.files,
        &registry,
        &mut walk_output.inaccessible_entries,
    );

    let census = CaseloadCensus {
        file_type_files,
        fallback_prune_applied: walk_output.fallback_prune_applied,
        max_files_limit: options.max_files.get(),
        max_depth_limit: options.max_depth.map(NonZeroUsize::get),
        truncated: walk_output.truncated,
        total_files: inventory.entries.len(),
        total_bytes: inventory.total_bytes,
        total_estimated_tokens: inventory.total_estimated_tokens,
        entries: inventory.entries,
        directory_rollups: inventory.directory_rollups,
        inaccessible_entries: walk_output.inaccessible_entries,
    };

    Ok(caseload.clone().with_census(census))
}
