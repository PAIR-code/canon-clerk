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

//! CLI driving adapter for the `canon-clerk census` subcommand (`docs/architecture/nodes/census.md` §5).

mod render;
#[cfg(test)]
mod tests;

use crate::caseload::Caseload;
use crate::census::{
    CensusError, CensusOptions, ENV_CENSUS_MAX_DEPTH, ENV_CENSUS_MAX_FILES, execute_census_on_disk,
    resolve_census_max_depth, resolve_census_max_files,
};
use crate::cli::CliError;
use crate::cli::args::CaseloadIoArgs;
use crate::cli::provenance::StageDisposition;
use crate::policy::PolicyError;
use crate::telemetry::{PipelineStage, TelemetrySession};
use clap::{Args, ValueEnum};
use render::{emit_inaccessible_warnings, render_census_output, resolve_effective_format};
use std::collections::BTreeMap;
use std::io::{IsTerminal, Read, Write};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

const CENSUS_EXAMPLES: &str = "\
Examples:
  # Scout the current repository (compact TSV in non-TTY/agent shells; stylish in TTY):
  canon-clerk census

  # Inventory a specific directory and emit canonicalized Caseload JSON:
  canon-clerk census ./path/to/repo --json

  # Cap traversal depth and entry count and archive the Caseload envelope:
  canon-clerk census --census-max-depth 4 --census-max-files 5000 --output-caseload census-caseload.json

  # Fast-forward a pre-populated .census Caseload without re-walking disk:
  canon-clerk census --caseload census-caseload.json --json";

/// Output presentation format for `canon-clerk census`.
#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum CensusFormat {
    /// Human-readable repository census summary with top-level directory rollups (interactive TTY default).
    Stylish,
    /// Canonicalized cumulative `Caseload` JSON envelope.
    Json,
    /// Unadorned tab-separated records (non-TTY / agent default).
    Compact,
}

/// Command-line arguments for `canon-clerk census`.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
#[command(
    about = "Deterministically inventory a target directory tree onto .census",
    long_about = "Repository Inventory Cataloger of the Caseload DAG (Branch D). Deterministically traverses a target directory tree with workspace-hermetic .gitignore awareness, scoped <scope>/.canons/file-types.yaml classification, selective 8 KiB peeking, and top-level directory rollups onto `.census` with zero tokens and zero credentials.",
    after_help = CENSUS_EXAMPLES
)]
pub struct CensusArgs {
    /// Target directory path to inventory (defaults to the current working directory).
    #[arg(
        value_name = "PATH",
        help = "Target directory path to inventory (defaults to current directory)"
    )]
    pub path: Option<PathBuf>,

    /// Maximum number of file entries to inventory before deterministic truncation.
    ///
    /// When omitted (`None`), falls back to `CANON_CLERK_CENSUS_MAX_FILES` and then the single-sourced
    /// core default cap (`DEFAULT_CENSUS_MAX_FILES_NONZERO`).
    #[arg(
        long = "census-max-files",
        value_name = "COUNT",
        help_heading = "Census Bounds",
        help = "Maximum number of file entries to inventory (fallback env: CANON_CLERK_CENSUS_MAX_FILES)"
    )]
    pub census_max_files: Option<NonZeroUsize>,

    /// Optional maximum directory traversal depth (unbounded by default).
    #[arg(
        long = "census-max-depth",
        value_name = "COUNT",
        help_heading = "Census Bounds",
        help = "Maximum directory traversal depth (default: unbounded; fallback env: CANON_CLERK_CENSUS_MAX_DEPTH)"
    )]
    pub census_max_depth: Option<NonZeroUsize>,

    /// Explicit output format (`stylish`, `json`, or `compact`; defaults to `compact` in non-TTY/CI/NO_COLOR and `stylish` in TTY).
    #[arg(
        long = "format",
        value_enum,
        help_heading = "Caseload & Output",
        help = "Format repository census output (default: compact in non-TTY/CI, stylish in TTY)"
    )]
    pub format: Option<CensusFormat>,

    #[command(flatten)]
    pub io: CaseloadIoArgs,
}

impl CensusArgs {
    /// Returns `true` when any explicit target path or `--census-*` bound override was supplied.
    pub fn has_explicit_overrides(&self) -> bool {
        self.path.is_some() || self.census_max_files.is_some() || self.census_max_depth.is_some()
    }
}

/// Maps a domain [`CensusError`] to the normative CLI exit code (`2` for root/bound/catalog errors, `1` for policy I/O).
pub(crate) fn map_census_error(err: CensusError) -> CliError {
    match err {
        CensusError::MissingOrUnreadableRoot { .. }
        | CensusError::NotADirectory { .. }
        | CensusError::InvalidBound { .. }
        | CensusError::Policy(PolicyError::InvalidPolicyFile { .. }) => {
            CliError::usage(err.to_string())
        }
        CensusError::Policy(PolicyError::Io { .. }) => CliError::runtime(err.to_string()),
    }
}

/// Executes `canon-clerk census` with explicit injectable `stdin`, `stdout`, `stderr`, workspace root,
/// environment map, TTY indicator, and [`TelemetrySession`].
///
/// # Errors
///
/// Returns [`CliError`] with exit code `2` on missing/inaccessible target root, non-directory target,
/// malformed `--caseload`, invalid or zero `--census-max-files` / `--census-max-depth` (CLI or env),
/// or malformed `<scope>/.canons/file-types.yaml`; returns exit code `1` on `--output-caseload`,
/// `stdout`, or `stderr` I/O failures.
#[allow(
    clippy::too_many_arguments,
    reason = "injectable CLI streams, env map, TTY flag, workspace root, and telemetry session are required for hermetic CLI testing"
)]
pub(crate) fn run_census_with_io(
    args: &CensusArgs,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    workspace_root: &Path,
    env: &BTreeMap<String, String>,
    stdout_is_tty: bool,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    let incoming_caseload = args.io.read_caseload(stdin)?;

    let (caseload, disp) = if incoming_caseload
        .as_ref()
        .is_some_and(|existing| existing.census.is_some())
        && !args.has_explicit_overrides()
    {
        (
            incoming_caseload.unwrap_or_default(),
            StageDisposition::PrePopulated,
        )
    } else {
        let max_files = resolve_census_max_files(
            args.census_max_files,
            env.get(ENV_CENSUS_MAX_FILES).map(String::as_str),
        )
        .map_err(map_census_error)?;
        let max_depth = resolve_census_max_depth(
            args.census_max_depth,
            env.get(ENV_CENSUS_MAX_DEPTH).map(String::as_str),
        )
        .map_err(map_census_error)?;

        let options = CensusOptions {
            max_files,
            max_depth,
        };
        let target_dir = resolve_target_dir(workspace_root, args.path.as_deref());
        let base_caseload = incoming_caseload.unwrap_or_default();

        let updated = telemetry.run_stage(PipelineStage::Census, |_scope| {
            execute_census_on_disk(&base_caseload, &target_dir, &options).map_err(map_census_error)
        })?;
        (updated, StageDisposition::Executed)
    };

    telemetry.finish_pipeline();
    args.io.write_output_caseload(&caseload)?;

    if let Some(census) = caseload.census.as_ref() {
        if disp == StageDisposition::Executed {
            emit_inaccessible_warnings(census, stderr)?;
        }
        let format = resolve_effective_format(args, env, stdout_is_tty);
        render_census_output(format, &caseload, census, disp, stdout)?;
    }

    Ok(caseload)
}

/// Executes `canon-clerk census` against `workspace_root` using process `stderr` and `stdout` TTY detection.
///
/// # Errors
///
/// Propagates [`CliError`] from [`run_census_with_io`].
pub fn run_census_with_env_and_telemetry(
    args: &CensusArgs,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    workspace_root: &Path,
    env: &BTreeMap<String, String>,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    let mut stderr = std::io::stderr();
    let stdout_is_tty = std::io::stdout().is_terminal();
    run_census_with_io(
        args,
        stdin,
        stdout,
        &mut stderr,
        workspace_root,
        env,
        stdout_is_tty,
        telemetry,
    )
}

fn resolve_target_dir(workspace_root: &Path, path_arg: Option<&Path>) -> PathBuf {
    match path_arg {
        Some(p) if p.is_absolute() => p.to_path_buf(),
        Some(p) => workspace_root.join(p),
        None => workspace_root.to_path_buf(),
    }
}
