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

//! Driving adapter for the read-only `report` projection command (`docs/architecture/report.md`).

use crate::cli::CliError;
use crate::cli::io::read_caseload_operand;
use crate::report::{
    ReportFormat, build_report_model, parse_telemetry_jsonl, render_html, render_markdown,
};
use clap::{Args, ValueEnum};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Output format selector for `canon-clerk report`.
#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReportCliFormat {
    /// Self-contained single-file HTML report with inline SVG charts.
    #[default]
    Html,
    /// GitHub Flavored Markdown with Mermaid diagrams and collapsible details.
    Markdown,
}

impl From<ReportCliFormat> for ReportFormat {
    fn from(value: ReportCliFormat) -> Self {
        match value {
            ReportCliFormat::Html => Self::Html,
            ReportCliFormat::Markdown => Self::Markdown,
        }
    }
}

/// Command-line arguments for the `report` projection subcommand.
#[derive(Args, Debug, Clone, PartialEq, Eq)]
#[command(after_help = "Examples:\n  \
      canon-clerk report caseload.json -o report.html\n  \
      canon-clerk report caseload.json --telemetry telemetry.jsonl -o report.html\n  \
      canon-clerk audit --diff - --json | canon-clerk report - --format markdown\n  \
      canon-clerk report caseload.json --json")]
pub struct ReportArgs {
    /// Primary operand: Caseload JSON file path, or `-` to read from standard input.
    #[arg(
        value_name = "CASELOAD|-",
        help = "Caseload JSON file path (or `-` for stdin)"
    )]
    pub caseload: String,

    /// Optional JSONL telemetry log file (produced by `--log-file`) to join stage timings and tokens.
    /// When omitted (`None`), the report renders Caseload data alone without stage timing or token overlays.
    #[arg(
        long = "telemetry",
        value_name = "PATH",
        help_heading = "Report Input",
        help = "Optional JSONL telemetry log file (from `--log-file`) to overlay timings and tokens"
    )]
    pub telemetry: Option<PathBuf>,

    /// Output format (`html` or `markdown`). Ignored when `--json` is enabled.
    #[arg(
        long = "format",
        value_enum,
        default_value_t = ReportCliFormat::Html,
        help_heading = "Output Formatting",
        help = "Output report format"
    )]
    pub format: ReportCliFormat,

    /// Emit unadorned structured `ReportModel` JSON to stdout (or `--output`) instead of HTML/Markdown.
    #[arg(
        long = "json",
        help_heading = "Output Formatting",
        help = "Emit unadorned ReportModel JSON instead of HTML or Markdown"
    )]
    pub json: bool,

    /// Write rendered report to a file instead of standard output.
    /// When omitted (`None`), output is written directly to `stdout`.
    #[arg(
        short = 'o',
        long = "output",
        value_name = "PATH",
        help_heading = "Output Formatting",
        help = "Write rendered report to file instead of stdout"
    )]
    pub output: Option<PathBuf>,
}

/// Executes the read-only `report` projection command.
///
/// # Errors
/// Returns [`CliError`] with exit code `2` if the `caseload` operand cannot be read or fails
/// `Caseload` JSON deserialization, or if `--telemetry` points to an unreadable or malformed
/// JSONL file. Returns [`CliError`] with exit code `1` if JSON serialization or writing to
/// `--output` / `stdout` fails.
pub fn run_report(
    args: &ReportArgs,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let caseload = read_caseload_operand(Some(&args.caseload), stdin)?.ok_or_else(|| {
        CliError::usage(
            "Missing required `<CASELOAD|->` operand.\n  \
             Hint: Pass a Caseload JSON file path or `-` to read from stdin.",
        )
    })?;
    let telemetry_events = match &args.telemetry {
        Some(path) => Some(read_telemetry_file(path)?),
        None => None,
    };

    let model = build_report_model(&caseload, telemetry_events.as_deref());
    let rendered = if args.json {
        serde_json::to_string_pretty(&model)
            .map(|mut s| {
                s.push('\n');
                s
            })
            .map_err(|err| CliError::runtime(format!("Failed to serialize report JSON: {err}")))?
    } else {
        match ReportFormat::from(args.format) {
            ReportFormat::Html => render_html(&model),
            ReportFormat::Markdown => render_markdown(&model),
        }
    };

    match &args.output {
        Some(out_path) => write_report_file(out_path, &rendered),
        None => stdout
            .write_all(rendered.as_bytes())
            .map_err(|err| CliError::runtime(format!("Failed to write report to stdout: {err}"))),
    }
}

fn read_telemetry_file(path: &Path) -> Result<Vec<crate::telemetry::TelemetryEvent>, CliError> {
    let raw = std::fs::read_to_string(path).map_err(|err| {
        CliError::usage(format!(
            "Failed to read telemetry file '{}': {err}\n  \
             Hint: Pass a valid JSONL file created with `--log-file <PATH>`.",
            path.display()
        ))
    })?;
    parse_telemetry_jsonl(&raw).map_err(|err| {
        CliError::usage(format!(
            "Failed to parse telemetry file '{}': {err}\n  \
             Hint: Ensure the file is newline-delimited JSON produced by `canon-clerk --log-file <PATH>`.",
            path.display()
        ))
    })
}

fn write_report_file(path: &Path, content: &str) -> Result<(), CliError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|err| {
            CliError::runtime(format!(
                "Failed to create output directory '{}': {err}",
                parent.display()
            ))
        })?;
    }
    std::fs::write(path, content).map_err(|err| {
        CliError::runtime(format!(
            "Failed to write report to '{}': {err}",
            path.display()
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caseload::Caseload;
    use std::io::Cursor;

    mod format_outputs {
        use super::*;

        #[test]
        fn test_run_report_reads_caseload_from_stdin_and_emits_html() {
            let json = serde_json::to_string(&Caseload::default()).unwrap_or_default();
            let mut stdin = Cursor::new(json.into_bytes());
            let mut stdout = Vec::new();
            let args = ReportArgs {
                caseload: "-".to_string(),
                telemetry: None,
                format: ReportCliFormat::Html,
                json: false,
                output: None,
            };
            let res = run_report(&args, &mut stdin, &mut stdout);
            assert!(res.is_ok());
            let out = String::from_utf8(stdout).unwrap_or_default();
            assert!(out.starts_with("<!DOCTYPE html>"));
            assert!(out.contains("PARTIAL CASELOAD"));
        }

        #[test]
        fn test_run_report_emits_markdown_to_stdout() {
            let json = serde_json::to_string(&Caseload::default()).unwrap_or_default();
            let mut stdin = Cursor::new(json.into_bytes());
            let mut stdout = Vec::new();
            let args = ReportArgs {
                caseload: "-".to_string(),
                telemetry: None,
                format: ReportCliFormat::Markdown,
                json: false,
                output: None,
            };
            let res = run_report(&args, &mut stdin, &mut stdout);
            assert!(res.is_ok());
            let out = String::from_utf8(stdout).unwrap_or_default();
            assert!(out.contains("# Canon Clerk Report"));
        }

        #[test]
        fn test_run_report_emits_unadorned_json_when_json_flag_enabled() {
            let json = serde_json::to_string(&Caseload::default()).unwrap_or_default();
            let mut stdin = Cursor::new(json.into_bytes());
            let mut stdout = Vec::new();
            let args = ReportArgs {
                caseload: "-".to_string(),
                telemetry: None,
                format: ReportCliFormat::Html,
                json: true,
                output: None,
            };
            let res = run_report(&args, &mut stdin, &mut stdout);
            assert!(res.is_ok());
            let parsed: Result<serde_json::Value, _> = serde_json::from_slice(&stdout);
            assert!(parsed.is_ok());
        }
    }

    mod error_handling {
        use super::*;

        #[test]
        fn test_run_report_missing_telemetry_file_returns_usage_exit_2() {
            let json = serde_json::to_string(&Caseload::default()).unwrap_or_default();
            let mut stdin = Cursor::new(json.into_bytes());
            let mut stdout = Vec::new();
            let args = ReportArgs {
                caseload: "-".to_string(),
                telemetry: Some(PathBuf::from("/nonexistent/canon-clerk-telemetry.jsonl")),
                format: ReportCliFormat::Html,
                json: false,
                output: None,
            };
            let err = run_report(&args, &mut stdin, &mut stdout).err();
            assert_eq!(err.as_ref().map(CliError::exit_code), Some(2));
            assert!(
                err.as_ref()
                    .map(ToString::to_string)
                    .unwrap_or_default()
                    .contains("Hint:")
            );
        }
    }
}
