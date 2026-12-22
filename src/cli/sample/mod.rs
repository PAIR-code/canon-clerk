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

//! CLI driving adapter for the `canon-clerk sample` subcommand (`docs/architecture/nodes/sample.md` §5).

mod render;
#[cfg(test)]
mod tests;

use crate::caseload::{Caseload, SampleStrategy};
use crate::census::{
    CensusOptions, ENV_CENSUS_MAX_DEPTH, ENV_CENSUS_MAX_FILES, execute_census_on_disk,
    resolve_census_max_depth, resolve_census_max_files,
};
use crate::cli::CliError;
use crate::cli::args::CaseloadIoArgs;
use crate::cli::census::map_census_error;
use crate::cli::provenance::StageDisposition;
use crate::sample::{
    ENV_SAMPLE_MAX_FILE_CHARS, ENV_SAMPLE_MAX_FILES, ENV_SAMPLE_MAX_TOTAL_CHARS, ENV_SAMPLE_SEED,
    ENV_SAMPLE_STRATEGY, SampleError, SampleOptions, execute_sample_on_disk,
    resolve_sample_max_file_chars, resolve_sample_max_files, resolve_sample_max_total_chars,
    resolve_sample_seed, resolve_sample_strategy,
};
use crate::telemetry::{PipelineStage, TelemetrySession};
use clap::{Args, ValueEnum};
use render::{
    emit_census_inaccessible_warnings, emit_sample_skip_warnings, render_sample_output,
    resolve_effective_format,
};
use std::collections::BTreeMap;
use std::io::{IsTerminal, Read, Write};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

const SAMPLE_EXAMPLES: &str = "\
Examples:
  # Deterministically sample the current repository (compact TSV in non-TTY/agent shells; stylish in TTY):
  canon-clerk sample

  # Sample a specific directory with explicit caps and seed, emitting canonicalized Caseload JSON:
  canon-clerk sample ./path/to/repo --sample-max-files 40 --sample-max-total-chars 150000 --sample-seed pass-2 --json

  # Pipe a pre-computed census Caseload over stdin without re-walking disk:
  canon-clerk census --json | canon-clerk sample --caseload -

  # Fast-forward a pre-populated .sample Caseload:
  canon-clerk sample --caseload sample-caseload.json --json";

/// CLI weighting strategy selector for `canon-clerk sample`.
#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleStrategyArg {
    /// Convex blend of equal-splits (per-stirpes), uniform (per-capita), and capped size-weighted (pro-rata).
    Blended,
    /// Hierarchical Equal-Splits Weighting with sibling-file bucketing (per-stirpes).
    EqualSplits,
    /// Equal weight per eligible file (per-capita).
    Uniform,
    /// Weight proportional to capped file byte size (pro-rata).
    SizeWeighted,
}

impl From<SampleStrategyArg> for SampleStrategy {
    fn from(arg: SampleStrategyArg) -> Self {
        match arg {
            SampleStrategyArg::Blended => Self::Blended,
            SampleStrategyArg::EqualSplits => Self::EqualSplits,
            SampleStrategyArg::Uniform => Self::Uniform,
            SampleStrategyArg::SizeWeighted => Self::SizeWeighted,
        }
    }
}

/// Output presentation format for `canon-clerk sample`.
#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleFormat {
    /// Human-readable sample summary with directory coverage (interactive TTY default).
    Stylish,
    /// Canonicalized cumulative `Caseload` JSON envelope.
    Json,
    /// Unadorned tab-separated records with leading summary & coverage lines (non-TTY / agent default).
    Compact,
}

/// Command-line arguments for `canon-clerk sample`.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
#[command(
    about = "Deterministically select a bounded, structurally representative file sample onto .sample",
    long_about = "Deterministic Repository Sampler of the Caseload DAG (Branch D). Consumes `.census` and applies Hierarchical Equal-Splits Weighting with sibling-file bucketing and Efraimidis-Spirakis weighted sampling without replacement under explicit file-count and character budgets onto `.sample` with zero tokens and zero credentials.",
    after_help = SAMPLE_EXAMPLES
)]
pub struct SampleArgs {
    /// Target directory path to sample (defaults to the current working directory).
    #[arg(
        value_name = "PATH",
        help = "Target directory path to sample (defaults to current directory)"
    )]
    pub path: Option<PathBuf>,

    /// Maximum number of text files to select.
    ///
    /// When omitted (`None`), falls back to `CANON_CLERK_SAMPLE_MAX_FILES` and then the
    /// single-sourced core default (`DEFAULT_SAMPLE_MAX_FILES_NONZERO`).
    #[arg(
        long = "sample-max-files",
        value_name = "COUNT",
        help_heading = "Sample Controls",
        help = "Maximum number of text files to select (fallback env: CANON_CLERK_SAMPLE_MAX_FILES)"
    )]
    pub sample_max_files: Option<NonZeroUsize>,

    /// Maximum UTF-8 character count for any single selected file.
    ///
    /// When omitted (`None`), falls back to `CANON_CLERK_SAMPLE_MAX_FILE_CHARS` and then the
    /// single-sourced core default (`DEFAULT_SAMPLE_MAX_FILE_CHARS_NONZERO`).
    #[arg(
        long = "sample-max-file-chars",
        value_name = "COUNT",
        help_heading = "Sample Controls",
        help = "Maximum UTF-8 characters per selected file (fallback env: CANON_CLERK_SAMPLE_MAX_FILE_CHARS)"
    )]
    pub sample_max_file_chars: Option<NonZeroUsize>,

    /// Maximum aggregate UTF-8 character budget across selected files.
    ///
    /// When omitted (`None`), falls back to `CANON_CLERK_SAMPLE_MAX_TOTAL_CHARS` and then the
    /// single-sourced core default (`DEFAULT_SAMPLE_MAX_TOTAL_CHARS_NONZERO`).
    #[arg(
        long = "sample-max-total-chars",
        value_name = "COUNT",
        help_heading = "Sample Controls",
        help = "Maximum aggregate UTF-8 characters across selected files (fallback env: CANON_CLERK_SAMPLE_MAX_TOTAL_CHARS)"
    )]
    pub sample_max_total_chars: Option<NonZeroUsize>,

    /// Deterministic weighting strategy (`blended`, `equal-splits`, `uniform`, or `size-weighted`).
    ///
    /// When omitted (`None`), falls back to `CANON_CLERK_SAMPLE_STRATEGY` and then `blended`.
    #[arg(
        long = "sample-strategy",
        value_enum,
        help_heading = "Sample Controls",
        help = "Weighting strategy: blended (default), equal-splits, uniform, or size-weighted (fallback env: CANON_CLERK_SAMPLE_STRATEGY)"
    )]
    pub sample_strategy: Option<SampleStrategyArg>,

    /// Deterministic sampling seed string.
    ///
    /// When omitted (`None`), falls back to `CANON_CLERK_SAMPLE_SEED` and then the single-sourced
    /// core default seed.
    #[arg(
        long = "sample-seed",
        value_name = "SEED",
        help_heading = "Sample Controls",
        help = "Deterministic sampling seed string (fallback env: CANON_CLERK_SAMPLE_SEED)"
    )]
    pub sample_seed: Option<String>,

    /// Maximum number of file entries to inventory during upstream `census`.
    ///
    /// When omitted (`None`), falls back to `CANON_CLERK_CENSUS_MAX_FILES` and then the
    /// single-sourced core census default.
    #[arg(
        long = "census-max-files",
        value_name = "COUNT",
        help_heading = "Census Bounds",
        help = "Maximum number of file entries for upstream census (fallback env: CANON_CLERK_CENSUS_MAX_FILES)"
    )]
    pub census_max_files: Option<NonZeroUsize>,

    /// Optional maximum directory traversal depth for upstream `census`.
    ///
    /// When omitted (`None`), falls back to `CANON_CLERK_CENSUS_MAX_DEPTH` and otherwise leaves
    /// traversal depth unbounded.
    #[arg(
        long = "census-max-depth",
        value_name = "COUNT",
        help_heading = "Census Bounds",
        help = "Maximum directory traversal depth for upstream census (fallback env: CANON_CLERK_CENSUS_MAX_DEPTH)"
    )]
    pub census_max_depth: Option<NonZeroUsize>,

    /// Explicit output format (`stylish`, `json`, or `compact`).
    ///
    /// When omitted (`None`), defaults to `compact` in non-interactive environments (`!isTTY`,
    /// `CI`, or `NO_COLOR`) and `stylish` in interactive TTY sessions.
    #[arg(
        long = "format",
        value_enum,
        help_heading = "Caseload & Output",
        help = "Format repository sample output (default: compact in non-TTY/CI, stylish in TTY)"
    )]
    pub format: Option<SampleFormat>,

    #[command(flatten)]
    pub io: CaseloadIoArgs,
}

impl SampleArgs {
    /// Returns `true` when any explicit target path or `--census-*` bound override was supplied.
    pub fn has_census_overrides(&self) -> bool {
        self.path.is_some() || self.census_max_files.is_some() || self.census_max_depth.is_some()
    }

    /// Returns `true` when any explicit target path, `--census-*`, or `--sample-*` override was supplied.
    pub fn has_sample_overrides(&self) -> bool {
        self.has_census_overrides()
            || self.sample_max_files.is_some()
            || self.sample_max_file_chars.is_some()
            || self.sample_max_total_chars.is_some()
            || self.sample_seed.is_some()
            || self.sample_strategy.is_some()
    }
}

/// Maps a domain [`SampleError`] to the normative CLI exit code (`2` for usage/root/bound/seed/caseload errors).
pub(crate) fn map_sample_error(err: SampleError) -> CliError {
    CliError::usage(err.to_string())
}

/// Executes `canon-clerk sample` with explicit injectable `stdin`, `stdout`, `stderr`, workspace root,
/// environment map, TTY indicator, and [`TelemetrySession`].
///
/// # Errors
///
/// Returns [`CliError`] with exit code `2` on missing/inaccessible target root, non-directory target,
/// malformed `--caseload`, invalid or zero `--sample-*`/`--census-*` bounds, empty `--sample-seed`,
/// or malformed `<scope>/.canons/file-types.yaml`; returns exit code `1` on `--output-caseload`,
/// `stdout`, or `stderr` I/O failures.
#[allow(
    clippy::too_many_arguments,
    reason = "injectable CLI streams, env map, TTY flag, workspace root, and telemetry session are required for hermetic CLI testing"
)]
pub(crate) fn run_sample_with_io(
    args: &SampleArgs,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    workspace_root: &Path,
    env: &BTreeMap<String, String>,
    stdout_is_tty: bool,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    let incoming_caseload = args.io.read_caseload(stdin)?;
    let target_dir = resolve_target_dir(workspace_root, args.path.as_deref());

    let (caseload, census_disp, sample_disp) = if incoming_caseload
        .as_ref()
        .is_some_and(|existing| existing.sample.is_some())
        && !args.has_sample_overrides()
    {
        let existing = incoming_caseload.unwrap_or_default();
        let census_disp = existing
            .census
            .as_ref()
            .map(|_| StageDisposition::PrePopulated);
        (existing, census_disp, StageDisposition::PrePopulated)
    } else {
        let (after_census, census_disp) =
            ensure_census(args, incoming_caseload, &target_dir, env, telemetry)?;

        let sample_options = resolve_sample_options(args, env)?;
        let updated = telemetry.run_stage(PipelineStage::Sample, |_scope| {
            execute_sample_on_disk(&after_census, &target_dir, &sample_options)
                .map_err(map_sample_error)
        })?;
        (updated, Some(census_disp), StageDisposition::Executed)
    };

    telemetry.finish_pipeline();
    args.io.write_output_caseload(&caseload)?;

    if census_disp == Some(StageDisposition::Executed)
        && let Some(census) = caseload.census.as_ref()
    {
        emit_census_inaccessible_warnings(census, stderr)?;
    }

    if let Some(sample) = caseload.sample.as_ref() {
        if sample_disp == StageDisposition::Executed {
            emit_sample_skip_warnings(sample, stderr)?;
        }
        let format = resolve_effective_format(args, env, stdout_is_tty);
        render_sample_output(format, &caseload, sample, census_disp, sample_disp, stdout)?;
    }

    Ok(caseload)
}

/// Executes `canon-clerk sample` against `workspace_root` using process `stderr` and `stdout` TTY detection.
///
/// # Errors
///
/// Propagates [`CliError`] from [`run_sample_with_io`].
pub fn run_sample_with_env_and_telemetry(
    args: &SampleArgs,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    workspace_root: &Path,
    env: &BTreeMap<String, String>,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    let mut stderr = std::io::stderr();
    let stdout_is_tty = std::io::stdout().is_terminal();
    run_sample_with_io(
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

fn ensure_census(
    args: &SampleArgs,
    incoming_caseload: Option<Caseload>,
    target_dir: &Path,
    env: &BTreeMap<String, String>,
    telemetry: &TelemetrySession<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if incoming_caseload
        .as_ref()
        .is_some_and(|existing| existing.census.is_some())
        && !args.has_census_overrides()
    {
        return Ok((
            incoming_caseload.unwrap_or_default(),
            StageDisposition::PrePopulated,
        ));
    }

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
    let census_options = CensusOptions {
        max_files,
        max_depth,
    };
    let base_caseload = incoming_caseload.unwrap_or_default();
    let updated = telemetry.run_stage(PipelineStage::Census, |_scope| {
        execute_census_on_disk(&base_caseload, target_dir, &census_options)
            .map_err(map_census_error)
    })?;
    Ok((updated, StageDisposition::Executed))
}

fn resolve_sample_options(
    args: &SampleArgs,
    env: &BTreeMap<String, String>,
) -> Result<SampleOptions, CliError> {
    let max_files = resolve_sample_max_files(
        args.sample_max_files,
        env.get(ENV_SAMPLE_MAX_FILES).map(String::as_str),
    )
    .map_err(map_sample_error)?;
    let max_file_chars = resolve_sample_max_file_chars(
        args.sample_max_file_chars,
        env.get(ENV_SAMPLE_MAX_FILE_CHARS).map(String::as_str),
    )
    .map_err(map_sample_error)?;
    let max_total_chars = resolve_sample_max_total_chars(
        args.sample_max_total_chars,
        env.get(ENV_SAMPLE_MAX_TOTAL_CHARS).map(String::as_str),
    )
    .map_err(map_sample_error)?;
    let seed = resolve_sample_seed(
        args.sample_seed.as_deref(),
        env.get(ENV_SAMPLE_SEED).map(String::as_str),
    )
    .map_err(map_sample_error)?;
    let strategy = resolve_sample_strategy(
        args.sample_strategy.map(SampleStrategy::from),
        env.get(ENV_SAMPLE_STRATEGY).map(String::as_str),
    )
    .map_err(map_sample_error)?;
    Ok(SampleOptions {
        max_files,
        max_file_chars,
        max_total_chars,
        seed,
        strategy,
    })
}

fn resolve_target_dir(workspace_root: &Path, path_arg: Option<&Path>) -> PathBuf {
    match path_arg {
        Some(p) if p.is_absolute() => p.to_path_buf(),
        Some(p) => workspace_root.join(p),
        None => workspace_root.to_path_buf(),
    }
}
