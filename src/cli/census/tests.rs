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
        assert!(out_non_tty.starts_with("entry\tsrc/main.rs\t"));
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
        assert!(out_tty.contains("Pipeline Provenance:"));
        assert!(out_tty.contains("Repository Census"));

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
        assert!(out_ci.starts_with("entry\tsrc/main.rs\t"));

        let explicit_stylish = parse_census_args(&["canon-clerk", "census", "--format", "stylish"]);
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
            Cli::try_parse_from(["canon-clerk", "discover", "--census-max-files", "10"]).is_err()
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
        assert!(stderr_str.contains("warning: census skipped inaccessible symlink `broken_link`"));
    }
}
