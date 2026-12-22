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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caseload::DEFAULT_CENSUS_MAX_FILES;
    use crate::cli::{Cli, Commands};
    use crate::report::build_report_model;
    use crate::telemetry::{RecordingTelemetrySink, SystemTelemetryClock, TelemetryEvent};
    use clap::{CommandFactory, Parser};
    use std::fs;
    use std::io::Cursor;
    use tempfile::TempDir;

    fn write_file(root: &Path, rel: &str, bytes: &[u8]) {
        let full = root.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(&full, bytes).expect("write fixture file");
    }

    fn parse_census_args(argv: &[&str]) -> CensusArgs {
        let cli = Cli::try_parse_from(argv).expect("parse census CLI args");
        match cli.command {
            Some(Commands::Census(args)) => args,
            other => panic!("expected Commands::Census, got {other:?}"),
        }
    }

    mod formatting_and_non_tty {
        use super::*;

        #[test]
        fn defaults_to_compact_tsv_when_non_tty_or_ci_or_no_color_and_stylish_when_tty() {
            let temp = TempDir::new().expect("tempdir");
            write_file(temp.path(), "src/main.rs", b"fn main() {}\n");
            let args = parse_census_args(&["canon-clerk", "census"]);
            let env = BTreeMap::new();

            let mut stdout_non_tty = Vec::new();
            let mut stderr = Vec::new();
            run_census_with_io(
                &args,
                &mut Cursor::new(Vec::new()),
                &mut stdout_non_tty,
                &mut stderr,
                temp.path(),
                &env,
                false,
                &TelemetrySession::noop(),
            )
            .expect("non-tty census succeeds");
            let out_non_tty = String::from_utf8(stdout_non_tty).expect("utf8");
            let lines: Vec<&str> = out_non_tty.lines().collect();
            assert!(
                lines[0].starts_with("rollup\tsrc\t1\t"),
                "compact output must lead with rollup lines: {out_non_tty}"
            );
            assert!(
                lines[1].starts_with("entry\tsrc/main.rs\t"),
                "entry lines must follow rollup lines: {out_non_tty}"
            );
            assert!(!out_non_tty.contains("Pipeline Provenance:"));

            let mut stdout_tty = Vec::new();
            run_census_with_io(
                &args,
                &mut Cursor::new(Vec::new()),
                &mut stdout_tty,
                &mut stderr,
                temp.path(),
                &env,
                true,
                &TelemetrySession::noop(),
            )
            .expect("tty census succeeds");
            let out_tty = String::from_utf8(stdout_tty).expect("utf8");
            for expected in [
                "Pipeline Provenance:",
                "Repository Census",
                "1 text file",
                "1 top-level dir",
                "Text Inventory (1 dir, 1 file,",
            ] {
                assert!(
                    out_tty.contains(expected),
                    "expected `{expected}` in stylish output: {out_tty}"
                );
            }
            assert!(
                !out_tty.contains("Binary Assets"),
                "stylish must omit Binary Assets section when no binary files exist: {out_tty}"
            );

            let mut ci_env = BTreeMap::new();
            ci_env.insert("CI".to_string(), "true".to_string());
            let mut stdout_ci = Vec::new();
            run_census_with_io(
                &args,
                &mut Cursor::new(Vec::new()),
                &mut stdout_ci,
                &mut stderr,
                temp.path(),
                &ci_env,
                true,
                &TelemetrySession::noop(),
            )
            .expect("CI census succeeds");
            let out_ci = String::from_utf8(stdout_ci).expect("utf8");
            assert!(out_ci.starts_with("rollup\tsrc\t1\t"));

            let explicit_stylish =
                parse_census_args(&["canon-clerk", "census", "--format", "stylish"]);
            let mut stdout_explicit = Vec::new();
            run_census_with_io(
                &explicit_stylish,
                &mut Cursor::new(Vec::new()),
                &mut stdout_explicit,
                &mut stderr,
                temp.path(),
                &ci_env,
                false,
                &TelemetrySession::noop(),
            )
            .expect("explicit stylish succeeds");
            assert!(
                String::from_utf8(stdout_explicit)
                    .expect("utf8")
                    .contains("Pipeline Provenance:")
            );
        }

        #[test]
        fn partitions_stylish_and_compact_by_content_class_with_deterministic_top_tags() {
            let temp = TempDir::new().expect("tempdir");
            write_file(temp.path(), "src/a.rs", b"pub fn a() {}\n");
            write_file(temp.path(), "src/b.rs", b"pub fn b() {}\n");
            write_file(temp.path(), "src/notes.md", b"# Notes\n");
            write_file(temp.path(), "assets/logo.png", b"\x89PNG\r\n\x1a\n\x00\x00");

            let compact_args = parse_census_args(&["canon-clerk", "census", "--format", "compact"]);
            let mut compact_out = Vec::new();
            let mut stderr = Vec::new();
            run_census_with_io(
                &compact_args,
                &mut Cursor::new(Vec::new()),
                &mut compact_out,
                &mut stderr,
                temp.path(),
                &BTreeMap::new(),
                false,
                &TelemetrySession::noop(),
            )
            .expect("compact census succeeds");
            let compact_text = String::from_utf8(compact_out).expect("utf8");
            let lines: Vec<&str> = compact_text.lines().collect();
            assert!(lines[0].starts_with("rollup\tassets\t0\t0\t0\t1\t10\t\timage"));
            assert!(lines[1].starts_with("rollup\tsrc\t3\t"));
            assert!(
                lines
                    .iter()
                    .any(|line| line.starts_with("entry\tassets/logo.png\t10\t-\tbinary\timage")),
                "binary entry must emit '-' in estimated_tokens column: {compact_text}"
            );

            let stylish_args = parse_census_args(&["canon-clerk", "census", "--format", "stylish"]);
            let mut stylish_out = Vec::new();
            run_census_with_io(
                &stylish_args,
                &mut Cursor::new(Vec::new()),
                &mut stylish_out,
                &mut stderr,
                temp.path(),
                &BTreeMap::new(),
                true,
                &TelemetrySession::noop(),
            )
            .expect("stylish census succeeds");
            let stylish_text = String::from_utf8(stylish_out).expect("utf8");
            // `programming`, `rust`, and `static-typed` appear on 2 files; `markdown` and `prose` on 1.
            // Deterministic tie-breaking orders by descending count then lexicographical slug.
            for expected in [
                "3 text files",
                "1 binary file",
                "2 top-level dirs",
                "Text Inventory (1 dir, 3 files,",
                "Binary Assets (1 dir, 1 file, 10 bytes):",
                "- assets (1 file, 10 bytes · image)",
                "· programming, rust, static-typed, markdown, prose",
            ] {
                assert!(
                    stylish_text.contains(expected),
                    "expected `{expected}` in stylish output: {stylish_text}"
                );
            }
        }

        #[test]
        fn broken_pipe_on_stdout_exits_cleanly_without_stderr_noise() {
            struct BrokenPipeWriter;
            impl Write for BrokenPipeWriter {
                fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
                    Err(std::io::Error::new(
                        std::io::ErrorKind::BrokenPipe,
                        "broken pipe",
                    ))
                }
                fn flush(&mut self) -> std::io::Result<()> {
                    Ok(())
                }
            }

            let temp = TempDir::new().expect("tempdir");
            write_file(temp.path(), "src/main.rs", b"fn main() {}\n");

            for argv in [
                vec!["canon-clerk", "census", "--format", "compact"],
                vec!["canon-clerk", "census", "--format", "stylish"],
                vec!["canon-clerk", "census", "--json"],
            ] {
                let args = parse_census_args(&argv);
                let mut stdout = BrokenPipeWriter;
                let mut stderr = Vec::new();
                run_census_with_io(
                    &args,
                    &mut Cursor::new(Vec::new()),
                    &mut stdout,
                    &mut stderr,
                    temp.path(),
                    &BTreeMap::new(),
                    false,
                    &TelemetrySession::noop(),
                )
                .expect("BrokenPipe on stdout must return Ok");
                assert!(
                    stderr.is_empty(),
                    "BrokenPipe must not emit stderr diagnostics"
                );
            }
        }

        #[test]
        fn empty_directory_exits_zero_with_hydrated_json_and_report_compatibility() {
            let temp = TempDir::new().expect("tempdir");
            let args = parse_census_args(&["canon-clerk", "census", "--json"]);
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();

            let caseload = run_census_with_io(
                &args,
                &mut Cursor::new(Vec::new()),
                &mut stdout,
                &mut stderr,
                temp.path(),
                &BTreeMap::new(),
                false,
                &TelemetrySession::noop(),
            )
            .expect("empty dir succeeds");

            assert!(stderr.is_empty());
            let raw_json = String::from_utf8(stdout).expect("utf8");
            let parsed: Caseload = serde_json::from_str(&raw_json).expect("valid Caseload JSON");
            assert_eq!(parsed, caseload);
            let census = parsed.census.as_ref().expect("census populated");
            assert_eq!(census.max_files_limit, DEFAULT_CENSUS_MAX_FILES);
            assert_eq!(census.total_files, 0);
            assert!(raw_json.contains("\"entries\": []"));
            assert!(raw_json.contains("\"directory_rollups\": []"));
            assert!(raw_json.contains("\"inaccessible_entries\": []"));

            // Verify canon-clerk-report cleanly projects a .census-populated Caseload envelope.
            let model = build_report_model(&parsed, None);
            assert!(serde_json::to_string(&model).is_ok());
        }
    }

    mod bounds_caseload_and_diagnostics {
        use super::*;

        #[test]
        fn honors_env_var_fallback_and_caseload_fast_forward_and_telemetry() {
            let temp = TempDir::new().expect("tempdir");
            write_file(temp.path(), "a.rs", b"fn a() {}\n");
            write_file(temp.path(), "b.rs", b"fn b() {}\n");
            write_file(temp.path(), "c.rs", b"fn c() {}\n");

            let archived = temp.path().join("census.json");
            let args = parse_census_args(&[
                "canon-clerk",
                "census",
                "--json",
                "--output-caseload",
                archived.to_str().expect("utf8 path"),
            ]);
            let mut env = BTreeMap::new();
            env.insert(ENV_CENSUS_MAX_FILES.to_string(), "2".to_string());

            let sink = RecordingTelemetrySink::default();
            let clock = SystemTelemetryClock::default();
            let telemetry = TelemetrySession::new(&sink, &clock);
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let first = run_census_with_io(
                &args,
                &mut Cursor::new(Vec::new()),
                &mut stdout,
                &mut stderr,
                temp.path(),
                &env,
                false,
                &telemetry,
            )
            .expect("first census succeeds");
            let first_census = first.census.as_ref().expect("census");
            assert!(first_census.truncated);
            assert_eq!(first_census.max_files_limit, 2);
            assert_eq!(first_census.total_files, 2);

            let events = sink.events();
            assert!(events.iter().any(|e| matches!(
                e,
                TelemetryEvent::StageStart {
                    stage: PipelineStage::Census,
                    ..
                }
            )));
            assert!(events.iter().any(|e| matches!(
                e,
                TelemetryEvent::StageFinish {
                    stage: PipelineStage::Census,
                    ..
                }
            )));

            // Fast-forward from archived caseload without re-walking disk (even against an empty dir).
            let empty = TempDir::new().expect("empty dir");
            let replay_args = parse_census_args(&[
                "canon-clerk",
                "census",
                "--caseload",
                archived.to_str().expect("utf8 path"),
                "--format",
                "stylish",
            ]);
            let mut replay_stdout = Vec::new();
            let mut replay_stderr = Vec::new();
            let replayed = run_census_with_io(
                &replay_args,
                &mut Cursor::new(Vec::new()),
                &mut replay_stdout,
                &mut replay_stderr,
                empty.path(),
                &BTreeMap::new(),
                true,
                &TelemetrySession::noop(),
            )
            .expect("fast-forward census succeeds");
            assert_eq!(replayed.census, first.census);
            let replay_text = String::from_utf8(replay_stdout).expect("utf8");
            assert!(replay_text.contains("(fast-forward: pre-populated)"));
        }

        #[test]
        fn missing_root_exits_two_with_remediation_and_out_of_closure_flags_rejected() {
            let temp = TempDir::new().expect("tempdir");
            let args = parse_census_args(&["canon-clerk", "census", "missing-subdir"]);
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let err = run_census_with_io(
                &args,
                &mut Cursor::new(Vec::new()),
                &mut stdout,
                &mut stderr,
                temp.path(),
                &BTreeMap::new(),
                false,
                &TelemetrySession::noop(),
            )
            .expect_err("missing target root must fail");
            assert_eq!(err.exit_code(), 2);
            assert!(err.to_string().contains("Verify the path exists"));

            assert!(
                Cli::try_parse_from(["canon-clerk", "discover", "--census-max-files", "10"])
                    .is_err()
            );

            let mut cmd = Cli::command();
            let sub = cmd
                .find_subcommand_mut("census")
                .expect("census subcommand registered");
            let help = sub.render_long_help().to_string();
            assert!(help.contains("Census Bounds:"));
            assert!(help.contains("Caseload & Output:"));
            assert!(help.contains("Examples:"));
        }

        #[cfg(unix)]
        #[test]
        fn writes_inaccessible_warnings_to_stderr_only_leaving_stdout_clean_json() {
            use std::os::unix::fs::symlink;

            let temp = TempDir::new().expect("tempdir");
            write_file(temp.path(), "ok.rs", b"fn ok() {}\n");
            symlink(
                temp.path().join("nonexistent-target"),
                temp.path().join("broken_link"),
            )
            .expect("symlink");

            let args = parse_census_args(&["canon-clerk", "census", "--json"]);
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            run_census_with_io(
                &args,
                &mut Cursor::new(Vec::new()),
                &mut stdout,
                &mut stderr,
                temp.path(),
                &BTreeMap::new(),
                false,
                &TelemetrySession::noop(),
            )
            .expect("census with broken symlink exits 0");

            let stdout_str = String::from_utf8(stdout).expect("utf8 stdout");
            let stderr_str = String::from_utf8(stderr).expect("utf8 stderr");
            let parsed: Caseload =
                serde_json::from_str(&stdout_str).expect("stdout must remain pure JSON");
            assert_eq!(
                parsed
                    .census
                    .as_ref()
                    .expect("census")
                    .inaccessible_entries
                    .len(),
                1
            );
            assert!(
                stderr_str.contains("warning: census skipped inaccessible symlink `broken_link`")
            );
        }
    }
}
