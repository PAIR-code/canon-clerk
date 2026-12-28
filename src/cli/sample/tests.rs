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

#![allow(clippy::expect_used, reason = "CLI integration tests")]

use super::*;
use crate::caseload::{
    DEFAULT_SAMPLE_MAX_FILES, DEFAULT_SAMPLE_MAX_TOTAL_CHARS, DEFAULT_SAMPLE_SEED,
    SampleSkipReason, SampleStopReason,
};
use crate::cli::{Cli, Commands};
use crate::telemetry::{NoopTelemetryClock, RecordingTelemetrySink, TelemetryEvent};
use clap::{CommandFactory, Parser};
use std::fs;
use std::io::{self, Cursor, ErrorKind};
use tempfile::TempDir;

fn write_file(root: &Path, rel: &str, bytes: &[u8]) {
    let full = root.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).expect("create parent dirs");
    }
    fs::write(&full, bytes).expect("write fixture file");
}

fn parse_sample_args(argv: &[&str]) -> SampleArgs {
    let cli = Cli::try_parse_from(argv).expect("parse sample CLI args");
    match cli.command {
        Some(Commands::Sample(args)) => args,
        other => unreachable!("expected Sample subcommand, got {other:?}"),
    }
}

struct BrokenPipeWriter;

impl Write for BrokenPipeWriter {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(ErrorKind::BrokenPipe, "broken pipe"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

mod flag_scoping_and_help {
    use super::*;

    #[test]
    fn sample_flags_are_accepted_on_sample_and_rejected_out_of_closure() {
        let args = parse_sample_args(&[
            "canon-clerk",
            "sample",
            "--sample-strategy",
            "equal-splits",
            "--sample-max-files",
            "25",
            "--sample-max-file-chars",
            "12000",
            "--sample-max-total-chars",
            "50000",
            "--sample-seed",
            "pass-2",
            "--census-max-files",
            "1000",
        ]);
        assert_eq!(args.sample_strategy, Some(SampleStrategyArg::EqualSplits));
        assert_eq!(args.sample_max_files.map(NonZeroUsize::get), Some(25));
        assert_eq!(
            args.sample_max_file_chars.map(NonZeroUsize::get),
            Some(12_000)
        );
        assert_eq!(
            args.sample_max_total_chars.map(NonZeroUsize::get),
            Some(50_000)
        );
        assert_eq!(args.sample_seed.as_deref(), Some("pass-2"));
        assert_eq!(args.census_max_files.map(NonZeroUsize::get), Some(1_000));

        for out_of_closure in [
            vec!["canon-clerk", "census", "--sample-max-files", "10"],
            vec!["canon-clerk", "census", "--sample-strategy", "uniform"],
            vec!["canon-clerk", "discover", "--sample-seed", "x"],
            vec!["canon-clerk", "validate", "--sample-max-file-chars", "100"],
            vec!["canon-clerk", "validate", "--sample-max-total-chars", "100"],
            vec!["canon-clerk", "audit", "--sample-max-files", "10"],
        ] {
            let err = Cli::try_parse_from(&out_of_closure)
                .expect_err("out-of-closure --sample-* flag must fail with usage error");
            assert_eq!(err.exit_code(), 2);
        }
    }

    #[test]
    fn help_groups_sample_controls_and_includes_examples() {
        let mut cmd = Cli::command();
        let sub = cmd
            .find_subcommand_mut("sample")
            .expect("sample subcommand exists");
        let help = sub.render_long_help().to_string();
        assert!(help.contains("Sample Controls"));
        assert!(help.contains("Census Bounds"));
        assert!(help.contains("Caseload & Output"));
        assert!(help.contains("Examples:"));
        assert!(help.contains("--caseload -"));
    }
}

mod caseload_fast_forward_and_env {
    use super::*;

    #[test]
    fn fast_forwards_census_from_stdin_and_sample_from_file() {
        let temp = TempDir::new().expect("tempdir");
        let root = temp.path();
        write_file(root, "src/lib.rs", b"pub fn alpha() {}\n");
        write_file(root, "docs/guide.md", b"# Guide\n");

        // Pre-compute .census Caseload JSON.
        let census_caseload =
            execute_census_on_disk(&Caseload::new(), root, &CensusOptions::default())
                .expect("census succeeds");
        let census_json = serde_json::to_string(&census_caseload).expect("serialize census");

        // Pipe .census over stdin via `--caseload -`.
        let args = parse_sample_args(&["canon-clerk", "sample", "--caseload", "-", "--json"]);
        let mut stdin = Cursor::new(census_json.as_bytes());
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let sink = RecordingTelemetrySink::new();
        let clock = NoopTelemetryClock;
        let session = TelemetrySession::new(&sink, &clock);

        let sampled = run_sample_with_io(
            &args,
            &mut stdin,
            &mut stdout,
            &mut stderr,
            root,
            &BTreeMap::new(),
            false,
            &session,
        )
        .expect("sample from stdin census succeeds");

        assert!(stderr.is_empty());
        let sample_data = sampled.sample.as_ref().expect(".sample populated");
        assert_eq!(sample_data.sampled_files, 2);
        assert_eq!(sample_data.seed, DEFAULT_SAMPLE_SEED);
        assert_eq!(sample_data.max_files_limit, DEFAULT_SAMPLE_MAX_FILES);
        assert_eq!(
            sample_data.max_total_chars_limit,
            DEFAULT_SAMPLE_MAX_TOTAL_CHARS
        );

        // Telemetry recorded `sample` (0 tokens) and NOT `census` (fast-forwarded).
        let events = sink.events();
        assert!(events.iter().any(|e| matches!(
            e,
            TelemetryEvent::StageFinish {
                stage: PipelineStage::Sample,
                usage,
                ..
            } if usage.as_ref().map_or(0, |u| u.total_tokens) == 0
        )));
        assert!(!events.iter().any(|e| matches!(
            e,
            TelemetryEvent::StageFinish {
                stage: PipelineStage::Census,
                ..
            }
        )));

        // Save .sample caseload and fast-forward it without re-running either stage.
        let caseload_path = root.join("sample-caseload.json");
        fs::write(
            &caseload_path,
            serde_json::to_string(&sampled).expect("serialize sample caseload"),
        )
        .expect("write caseload file");

        let ff_args = parse_sample_args(&[
            "canon-clerk",
            "sample",
            "--caseload",
            caseload_path.to_str().expect("utf8 path"),
            "--format",
            "stylish",
        ]);
        let mut ff_stdout = Vec::new();
        let mut ff_stderr = Vec::new();
        let ff_sink = RecordingTelemetrySink::new();
        let ff_session = TelemetrySession::new(&ff_sink, &clock);

        run_sample_with_io(
            &ff_args,
            &mut Cursor::new(b""),
            &mut ff_stdout,
            &mut ff_stderr,
            root,
            &BTreeMap::new(),
            true,
            &ff_session,
        )
        .expect("fast-forward sample succeeds");

        let rendered = String::from_utf8(ff_stdout).expect("utf8 stylish");
        assert!(rendered.contains("fast-forward: pre-populated"));
        assert!(!ff_sink.events().iter().any(|e| matches!(
            e,
            TelemetryEvent::StageFinish {
                stage: PipelineStage::Sample,
                ..
            }
        )));
    }

    #[test]
    fn env_var_precedence_and_invalid_env_exits_2() {
        let temp = TempDir::new().expect("tempdir");
        let root = temp.path();
        write_file(root, "a.rs", b"fn a() {}\n");
        write_file(root, "b.rs", b"fn b() {}\n");

        let mut env = BTreeMap::new();
        env.insert(ENV_SAMPLE_MAX_FILES.to_string(), "1".to_string());
        env.insert(ENV_SAMPLE_MAX_TOTAL_CHARS.to_string(), "500".to_string());
        env.insert(ENV_SAMPLE_SEED.to_string(), "env-seed".to_string());

        let args = parse_sample_args(&["canon-clerk", "sample", "--json"]);
        let sink = RecordingTelemetrySink::new();
        let clock = NoopTelemetryClock;
        let session = TelemetrySession::new(&sink, &clock);
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();

        let out = run_sample_with_io(
            &args,
            &mut Cursor::new(b""),
            &mut stdout,
            &mut stderr,
            root,
            &env,
            false,
            &session,
        )
        .expect("env sample succeeds");
        let sample = out.sample.expect(".sample populated");
        assert_eq!(sample.max_files_limit, 1);
        assert_eq!(sample.max_total_chars_limit, 500);
        assert_eq!(sample.seed, "env-seed");
        assert_eq!(sample.stop_reason, SampleStopReason::MaxFiles);

        // Invalid env var exits 2 with actionable remediation.
        env.insert(ENV_SAMPLE_MAX_FILES.to_string(), "0".to_string());
        let err = run_sample_with_io(
            &args,
            &mut Cursor::new(b""),
            &mut Vec::new(),
            &mut Vec::new(),
            root,
            &env,
            false,
            &session,
        )
        .expect_err("zero max files must fail");
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains(ENV_SAMPLE_MAX_FILES));
    }
}

mod output_ergonomics_and_edge_cases {
    use super::*;

    #[test]
    fn non_tty_defaults_to_compact_with_leading_summary_and_coverage_and_stderr_warnings() {
        let temp = TempDir::new().expect("tempdir");
        let root = temp.path();
        write_file(root, "src/lib.rs", b"pub fn hi() {}\n");
        let mut bad_bytes = vec![b'a'; 8192];
        bad_bytes.extend_from_slice(&[0xff, 0xfe]);
        write_file(root, "bad.txt", &bad_bytes);

        let args = parse_sample_args(&["canon-clerk", "sample"]);
        let sink = RecordingTelemetrySink::new();
        let clock = NoopTelemetryClock;
        let session = TelemetrySession::new(&sink, &clock);
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();

        run_sample_with_io(
            &args,
            &mut Cursor::new(b""),
            &mut stdout,
            &mut stderr,
            root,
            &BTreeMap::new(),
            false,
            &session,
        )
        .expect("compact sample succeeds");

        let out_text = String::from_utf8(stdout).expect("utf8 stdout");
        let lines: Vec<&str> = out_text.lines().collect();
        assert!(lines[0].starts_with("summary\tblended\tdefault\texhausted\t1/2\t"));
        assert!(lines[1].starts_with("coverage\t"));
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("entry\tsrc/lib.rs\t1\t"))
        );
        assert!(
            lines
                .iter()
                .any(|l| *l == format!("skipped\tbad.txt\t{}", SampleSkipReason::NonUtf8))
        );

        let err_text = String::from_utf8(stderr).expect("utf8 stderr");
        assert!(err_text.contains("warning: sample skipped `bad.txt` (non_utf8)"));
    }

    #[test]
    fn empty_directory_exits_0_and_broken_pipe_is_graceful() {
        let temp = TempDir::new().expect("tempdir");
        let root = temp.path();

        let args = parse_sample_args(&["canon-clerk", "sample", "--json"]);
        let sink = RecordingTelemetrySink::new();
        let clock = NoopTelemetryClock;
        let session = TelemetrySession::new(&sink, &clock);
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();

        let out = run_sample_with_io(
            &args,
            &mut Cursor::new(b""),
            &mut stdout,
            &mut stderr,
            root,
            &BTreeMap::new(),
            false,
            &session,
        )
        .expect("empty dir exits 0");
        let sample = out.sample.expect(".sample hydrated");
        assert_eq!(sample.sampled_files, 0);
        assert_eq!(sample.stop_reason, SampleStopReason::Exhausted);

        // BrokenPipe on stdout returns Ok (exit 0) without stderr noise.
        let mut bp_stderr = Vec::new();
        run_sample_with_io(
            &args,
            &mut Cursor::new(b""),
            &mut BrokenPipeWriter,
            &mut bp_stderr,
            root,
            &BTreeMap::new(),
            false,
            &session,
        )
        .expect("BrokenPipe returns Ok");
        assert!(bp_stderr.is_empty());
    }
}
