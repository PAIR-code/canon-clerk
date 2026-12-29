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

//! CLI driving adapter for the `canon-clerk discover` subcommand.

use crate::caseload::{Caseload, CaseloadDiscovery};
use crate::cli::CliError;
use crate::cli::args::{
    CanonSelectionArgs, CaseloadIoArgs, FilingSourceArgs, RejectedGithubIssueArgs,
};
use crate::cli::io::ensure_single_stdin_source_with_canons;
use crate::cli::scheduler::feeders::run_filing_discover_on_disk;
use crate::telemetry::TelemetrySession;
use clap::{Args, ValueEnum};
use std::env;
use std::io::{Read, Write};
use std::path::Path;

const DISCOVER_EXAMPLES: &str = "\
Examples:
  # Discover candidate canons matching working tree diff:
  git diff origin/main | canon-clerk discover --diff -

  # Discover candidate canons for explicit target paths:
  canon-clerk discover src/lib.rs 'src/**/*.rs'

  # Discover all canons across the repository corpus:
  canon-clerk discover --all-canons

  # Predicate check (silent; exits 0 if matches exist, 1 if none):
  canon-clerk discover --diff - -q

  # Emit discovery Caseload JSON to standard output:
  canon-clerk discover --all-targets --json";

/// Output presentation format for `canon-clerk discover`.
#[derive(ValueEnum, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DiscoverFormat {
    /// Human-readable discovery summary with pipeline provenance and trigger joins.
    #[default]
    Stylish,
    /// Full cumulative `Caseload` JSON envelope.
    Json,
    /// Delimiter-separated (`<canon>\t<matched_exhibits>`) one-line-per-canon output.
    Compact,
}

/// Command-line arguments for `canon-clerk discover`.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
#[command(
    about = "Identify candidate canons and prune un-inspected exhibits for a Caseload filing",
    long_about = "Multi-plane relevance sieve and dual pruning gate of the Caseload DAG (Branch A). Materializes target file exhibits, verifies `exists:` preconditions, enforces monorepo scope containment, matches `triggers:` and `inspect:` planes, and populates `.discovery` on the cumulative Caseload.",
    after_help = DISCOVER_EXAMPLES
)]
pub struct DiscoverArgs {
    #[command(flatten)]
    pub filing: FilingSourceArgs,

    #[command(flatten)]
    pub rejected_github_issue: RejectedGithubIssueArgs,

    #[command(flatten)]
    pub canons: CanonSelectionArgs,

    /// Predicate mode: suppress stdout and indicate candidate canon match presence via exit code (`0` or `1`).
    #[arg(
        short = 'q',
        long = "quiet",
        help_heading = "Discovery Options",
        help = "Predicate mode: suppress stdout and exit 1 if zero candidate canons matched"
    )]
    pub quiet: bool,

    /// Output format for matched canons and triggering exhibits (`stylish`, `json`, or `compact`).
    #[arg(
        long = "format",
        value_enum,
        default_value_t = DiscoverFormat::Stylish,
        help_heading = "Caseload & Output",
        help = "Format matched canons and triggering files"
    )]
    pub format: DiscoverFormat,

    #[command(flatten)]
    pub io: CaseloadIoArgs,
}

/// Executes the `discover` CLI subcommand against `workspace_root` with an explicit [`TelemetrySession`].
pub fn run_discover_with_telemetry(
    args: &DiscoverArgs,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    workspace_root: &Path,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    args.rejected_github_issue
        .validate_intermediate("discover")?;
    ensure_single_stdin_source_with_canons(
        &args.filing,
        Some(&args.canons),
        args.io.caseload.as_deref(),
    )?;

    let incoming_caseload = args.io.read_caseload(stdin)?;
    let caseload = run_filing_discover_on_disk(
        &args.filing,
        &args.canons,
        incoming_caseload,
        workspace_root,
        stdin,
        telemetry,
    )?;
    telemetry.finish_pipeline();

    args.io.write_output_caseload(&caseload)?;

    let discovery = caseload.discovery.clone().unwrap_or_default();

    if args.quiet {
        if discovery.candidate_canons.is_empty() {
            return Err(CliError::silent(1));
        }
        return Ok(caseload);
    }

    render_discover_output(args, &caseload, &discovery, stdout)?;
    Ok(caseload)
}

/// Executes the `discover` CLI subcommand against the provided `stdin`, `stdout`, and `workspace_root`.
pub fn run_discover_in_workspace(
    args: &DiscoverArgs,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    workspace_root: &Path,
) -> Result<Caseload, CliError> {
    run_discover_with_telemetry(
        args,
        stdin,
        stdout,
        workspace_root,
        &TelemetrySession::noop(),
    )
}

/// Executes the `discover` CLI subcommand using the current working directory as `workspace_root`.
pub fn run_discover(
    args: &DiscoverArgs,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
) -> Result<Caseload, CliError> {
    let cwd = env::current_dir().map_err(|err| {
        CliError::runtime(format!(
            "Failed to determine current working directory: {err}"
        ))
    })?;
    run_discover_in_workspace(args, stdin, stdout, &cwd)
}

fn render_discover_output(
    args: &DiscoverArgs,
    caseload: &Caseload,
    discovery: &CaseloadDiscovery,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let effective_format = if args.io.json {
        DiscoverFormat::Json
    } else {
        args.format
    };

    match effective_format {
        DiscoverFormat::Json => {
            let serialized = serde_json::to_string_pretty(caseload).map_err(|err| {
                CliError::runtime(format!("Failed to serialize Caseload JSON: {err}"))
            })?;
            writeln!(stdout, "{serialized}").map_err(|err| {
                CliError::runtime(format!("Failed to write JSON to stdout: {err}"))
            })?;
        }
        DiscoverFormat::Compact => {
            for canon_ref in &discovery.candidate_canons {
                let joined = discovery
                    .triggers_join
                    .get(canon_ref)
                    .map(|items| items.join(","))
                    .unwrap_or_default();
                writeln!(stdout, "{canon_ref}\t{joined}").map_err(|err| {
                    CliError::runtime(format!("Failed to write compact output to stdout: {err}"))
                })?;
            }
        }
        DiscoverFormat::Stylish => {
            render_stylish_summary(discovery, stdout).map_err(|err| {
                CliError::runtime(format!("Failed to write summary to stdout: {err}"))
            })?;
        }
    }

    Ok(())
}

fn render_stylish_summary(
    discovery: &CaseloadDiscovery,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    writeln!(stdout, "Discovery Summary:")?;
    writeln!(stdout, "  Mode             : {}", discovery.mode.as_str())?;
    writeln!(
        stdout,
        "  Target Files     : {} file(s)",
        discovery.target_files.len()
    )?;
    writeln!(
        stdout,
        "  Candidate Canons : {} matched",
        discovery.candidate_canons.len()
    )?;

    for canon_ref in &discovery.candidate_canons {
        let joined = discovery
            .triggers_join
            .get(canon_ref)
            .filter(|items| !items.is_empty())
            .map(|items| format!(" ({})", items.join(", ")))
            .unwrap_or_default();
        writeln!(stdout, "    - {canon_ref}{joined}")?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    mod source_and_stdin_guards {
        use super::*;

        #[test]
        fn test_naked_discover_fails_with_exit_code_2() {
            let args = DiscoverArgs::default();
            let mut stdin = Cursor::new(b"");
            let mut stdout = Vec::new();
            let err = run_discover(&args, &mut stdin, &mut stdout).expect_err("naked must fail");
            assert_eq!(err.exit_code(), 2);
            assert!(err.to_string().contains("Hint:"));
        }

        #[test]
        fn test_conflicting_stdin_operands_rejected_with_exit_code_2() {
            let args = DiscoverArgs {
                filing: FilingSourceArgs {
                    diff: Some("-".to_string()),
                    ..FilingSourceArgs::default()
                },
                io: CaseloadIoArgs {
                    caseload: Some("-".to_string()),
                    ..CaseloadIoArgs::default()
                },
                ..DiscoverArgs::default()
            };
            let mut stdin = Cursor::new(b"");
            let mut stdout = Vec::new();
            let err =
                run_discover(&args, &mut stdin, &mut stdout).expect_err("multiple stdin must fail");
            assert_eq!(err.exit_code(), 2);
            assert!(err.to_string().contains("Hint:"));
        }

        #[test]
        fn test_invalid_glob_syntax_exits_with_code_2() {
            let args = DiscoverArgs {
                canons: CanonSelectionArgs {
                    all_canons: true,
                    canon: vec![".canons/[unclosed/*.md".to_string()],
                    ..CanonSelectionArgs::default()
                },
                ..DiscoverArgs::default()
            };
            let mut stdin = Cursor::new(b"");
            let mut stdout = Vec::new();
            let err =
                run_discover(&args, &mut stdin, &mut stdout).expect_err("invalid glob must fail");
            assert_eq!(err.exit_code(), 2);
            assert!(err.to_string().contains("Hint:"));
        }
    }

    mod execution_and_formats {
        use super::*;
        use std::fs;

        struct TempDiscoverWorkspace {
            dir: tempfile::TempDir,
        }

        impl TempDiscoverWorkspace {
            fn new(label: &str) -> Self {
                let dir = tempfile::Builder::new()
                    .prefix(&format!("canon-clerk-discover-ut-{label}-"))
                    .tempdir()
                    .expect("create temp dir");
                let path = dir.path();
                fs::create_dir_all(path.join(".canons")).expect("create .canons");
                fs::create_dir_all(path.join("src")).expect("create src");
                fs::write(
                    path.join(".canons/rust-modules-must-compile.canon.md"),
                    "---\ntrigger-policy-chain:\n  - allow: \"src/**/*.rs\"\n---\nRust modules MUST compile cleanly.\n",
                )
                .expect("write rust fixture canon");
                fs::write(
                    path.join(".canons/readme-must-be-concise.canon.md"),
                    "---\ntrigger-policy-chain:\n  - allow: \"README.md\"\n---\nREADME files MUST be concise.\n",
                )
                .expect("write readme fixture canon");
                fs::write(
                    path.join(".canons/README.md"),
                    "# Non-Canon Documentation\n\nThis file must be ignored by discover.\n",
                )
                .expect("write non-canon .canons/README.md");
                fs::write(path.join("src/lib.rs"), "pub fn fixture() {}\n")
                    .expect("write src/lib.rs");
                Self { dir }
            }

            fn path(&self) -> &std::path::Path {
                self.dir.path()
            }
        }

        #[test]
        fn test_all_canons_discovers_workspace_and_builtin_corpus() {
            let ws = TempDiscoverWorkspace::new("all-canons");
            let args = DiscoverArgs {
                canons: CanonSelectionArgs {
                    all_canons: true,
                    ..CanonSelectionArgs::default()
                },
                io: CaseloadIoArgs {
                    json: true,
                    ..CaseloadIoArgs::default()
                },
                ..DiscoverArgs::default()
            };
            let mut stdin = Cursor::new(b"");
            let mut stdout = Vec::new();
            let caseload = run_discover_in_workspace(&args, &mut stdin, &mut stdout, ws.path())
                .expect("discover --all-canons");
            let disc = caseload.discovery.expect("discovery populated");
            assert_eq!(disc.mode.as_str(), "all-canons");
            assert!(
                disc.candidate_canons
                    .contains(&".canons/rust-modules-must-compile.canon.md".to_string())
            );
            assert!(
                !disc
                    .candidate_canons
                    .contains(&".canons/README.md".to_string()),
                "non-canon .canons/README.md must be excluded from discovery"
            );
            assert!(
                disc.candidate_canons
                    .iter()
                    .any(|c| c.starts_with("standard:"))
            );
        }

        #[test]
        fn test_predicate_quiet_mode_exits_1_on_zero_matches() {
            let ws = TempDiscoverWorkspace::new("quiet-miss");
            let args = DiscoverArgs {
                filing: FilingSourceArgs {
                    targets: vec!["src/lib.rs".to_string()],
                    ..FilingSourceArgs::default()
                },
                canons: CanonSelectionArgs {
                    canon: vec![".canons/readme-must-be-concise.canon.md".to_string()],
                    ..CanonSelectionArgs::default()
                },
                quiet: true,
                ..DiscoverArgs::default()
            };
            let mut stdin = Cursor::new(b"");
            let mut stdout = Vec::new();
            let err = run_discover_in_workspace(&args, &mut stdin, &mut stdout, ws.path())
                .expect_err("zero matches in -q must fail");
            assert_eq!(err.exit_code(), 1);
            assert!(err.is_silent());
            assert!(stdout.is_empty());
        }

        #[test]
        fn test_compact_format_emits_tab_separated_lines() {
            let ws = TempDiscoverWorkspace::new("compact");
            let args = DiscoverArgs {
                filing: FilingSourceArgs {
                    targets: vec!["src/lib.rs".to_string()],
                    ..FilingSourceArgs::default()
                },
                canons: CanonSelectionArgs {
                    no_standard_canons: true,
                    ..CanonSelectionArgs::default()
                },
                format: DiscoverFormat::Compact,
                ..DiscoverArgs::default()
            };
            let mut stdin = Cursor::new(b"");
            let mut stdout = Vec::new();
            let caseload = run_discover_in_workspace(&args, &mut stdin, &mut stdout, ws.path())
                .expect("discover compact");
            let disc = caseload.discovery.expect("discovery populated");
            assert_eq!(
                disc.candidate_canons,
                vec![".canons/rust-modules-must-compile.canon.md".to_string()]
            );
            let rendered = String::from_utf8(stdout).expect("utf8");
            assert!(rendered.contains('\t'));
        }

        #[test]
        fn test_policy_file_on_disk_exit_code_2_on_invalid_and_nested_warning_ignored() {
            let ws = TempDiscoverWorkspace::new("policy-file-cli");
            // Create a valid root policy file and an ignored nested policy file inside `.canons/security/`
            std::fs::write(
                ws.path().join(".canons/policy-chains.yaml"),
                "canon-policy-chain:\n  - deny: \"standard:**\"\n  - deny: \"readme-must-be-concise\"\n",
            )
            .expect("write root policy file");
            std::fs::create_dir_all(ws.path().join(".canons/security")).expect("mkdir security");
            std::fs::write(
                ws.path().join(".canons/security/policy-chains.yaml"),
                "this is invalid yaml: [unclosed",
            )
            .expect("write nested policy file");

            let args = DiscoverArgs {
                canons: CanonSelectionArgs {
                    all_canons: true,
                    ..CanonSelectionArgs::default()
                },
                format: DiscoverFormat::Json,
                ..DiscoverArgs::default()
            };
            let mut stdin = Cursor::new(b"");
            let mut stdout = Vec::new();
            let caseload = run_discover_in_workspace(&args, &mut stdin, &mut stdout, ws.path())
                .expect("valid root policy file with ignored nested policy file must succeed");
            let disc = caseload.discovery.expect("discovery");
            assert_eq!(
                disc.policy_files,
                vec![".canons/policy-chains.yaml".to_string()]
            );
            assert_eq!(
                disc.candidate_canons,
                vec![".canons/rust-modules-must-compile.canon.md".to_string()]
            );

            // Now write a forbidden credential key in root `.canons/policy-chains.yaml` -> exit code 2
            std::fs::write(
                ws.path().join(".canons/policy-chains.yaml"),
                "providers:\n  gemini:\n    apiKey: secret\n",
            )
            .expect("write invalid root policy file");
            let mut stdin2 = Cursor::new(b"");
            let mut stdout2 = Vec::new();
            let err = run_discover_in_workspace(&args, &mut stdin2, &mut stdout2, ws.path())
                .expect_err("credential key in .canons/policy-chains.yaml must fail fast");
            assert_eq!(err.exit_code(), 2);
            assert!(err.to_string().contains("config.json"));
        }

        #[test]
        fn test_policy_selector_hygiene_cli_exit_code_2_and_non_fatal_zero_match() {
            let ws = TempDiscoverWorkspace::new("policy-selector-hygiene-cli");
            let args = DiscoverArgs {
                canons: CanonSelectionArgs {
                    all_canons: true,
                    ..CanonSelectionArgs::default()
                },
                ..DiscoverArgs::default()
            };

            for (raw_yaml, expected_substr) in [
                (
                    "canon-policy-chain:\n  - deny: \"standards:cli/**\"\n",
                    "Did you mean `standard:`?",
                ),
                (
                    "canon-policy-chain:\n  - deny: \"inline:foo\"\n",
                    "CLI-only",
                ),
                (
                    "canon-policy-chain:\n  - deny: \"standard:cli\"\n",
                    "standard:cli/**",
                ),
            ] {
                std::fs::write(ws.path().join(".canons/policy-chains.yaml"), raw_yaml)
                    .expect("write policy file");
                let mut stdin = Cursor::new(b"");
                let mut stdout = Vec::new();
                let err = run_discover_in_workspace(&args, &mut stdin, &mut stdout, ws.path())
                    .expect_err("invalid selector must fail fast");
                assert_eq!(err.exit_code(), 2);
                assert!(
                    err.to_string().contains(expected_substr),
                    "error `{err}` missing `{expected_substr}`"
                );
            }

            // Zero-match valid standard selector must remain non-fatal (exit 0)
            std::fs::write(
                ws.path().join(".canons/policy-chains.yaml"),
                "canon-policy-chain:\n  - deny: \"standard:api-desgin/**\"\n",
            )
            .expect("write zero-match policy file");
            let mut stdin = Cursor::new(b"");
            let mut stdout = Vec::new();
            let caseload = run_discover_in_workspace(&args, &mut stdin, &mut stdout, ws.path())
                .expect("zero-match standard selector must be non-fatal");
            assert!(caseload.discovery.is_some());
        }

        #[test]
        fn test_validate_all_canons_respects_unconditional_policy_file() {
            let ws = TempDiscoverWorkspace::new("policy-validate-all-canons");
            std::fs::write(
                ws.path().join(".canons/policy-chains.yaml"),
                "canon-policy-chain:\n  - deny: \"standard:**\"\n  - deny: \"readme-must-be-concise\"\n",
            )
            .expect("write policy file");

            let args = crate::cli::ValidateArgs {
                canons: CanonSelectionArgs {
                    all_canons: true,
                    ..CanonSelectionArgs::default()
                },
                ..crate::cli::ValidateArgs::default()
            };
            let mut stdin = Cursor::new(b"");
            let mut stdout = Vec::new();
            let caseload = crate::cli::validate::run_validate_with_env_and_telemetry(
                &args,
                &mut stdin,
                &mut stdout,
                ws.path(),
                &std::collections::BTreeMap::new(),
                &TelemetrySession::noop(),
            )
            .expect("validate --all-canons");
            let disc = caseload.discovery.expect("discovery");
            assert_eq!(
                disc.policy_files,
                vec![".canons/policy-chains.yaml".to_string()]
            );
            assert_eq!(
                disc.candidate_canons,
                vec![".canons/rust-modules-must-compile.canon.md".to_string()]
            );
            let val = caseload.validation.expect("validation");
            assert_eq!(val.canon_count(), 1);
            assert_eq!(val.policy_count(), 1);
            assert!(
                val.results
                    .contains_key(".canons/rust-modules-must-compile.canon.md")
            );
            assert!(val.results.contains_key(".canons/policy-chains.yaml"));
        }

        #[test]
        fn test_file_types_yaml_on_disk_exit_code_2_on_shadowing_and_clean_scoped_run() {
            let ws = TempDiscoverWorkspace::new("scoped-file-types-on-disk");
            std::fs::create_dir_all(ws.path().join("packages/api/.canons"))
                .expect("create packages/api/.canons");
            std::fs::create_dir_all(ws.path().join("packages/api/gen"))
                .expect("create packages/api/gen");
            std::fs::write(ws.path().join("packages/api/gen/v1.pb.go"), "package gen\n")
                .expect("write target file");
            std::fs::write(
                ws.path().join("packages/api/.canons/file-types.yaml"),
                "file-types:\n  api-gen:\n    - allow: \"gen/**\"\n",
            )
            .expect("write valid scoped file-types.yaml");
            std::fs::write(
                ws.path().join("packages/api/.canons/api-gen-must-be-checked.canon.md"),
                "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: api-gen\n---\nGenerated API code MUST remain immutable.\n",
            )
            .expect("write scoped canon");

            let args = DiscoverArgs {
                filing: FilingSourceArgs {
                    targets: vec!["packages/api/gen/v1.pb.go".to_string()],
                    ..FilingSourceArgs::default()
                },
                canons: CanonSelectionArgs {
                    no_standard_canons: true,
                    ..CanonSelectionArgs::default()
                },
                ..DiscoverArgs::default()
            };
            let mut stdin = Cursor::new(b"");
            let mut stdout = Vec::new();
            let caseload = run_discover_in_workspace(&args, &mut stdin, &mut stdout, ws.path())
                .expect("discover with valid scoped file-types.yaml");
            let disc = caseload.discovery.expect("discovery");
            assert_eq!(
                disc.file_type_files,
                vec!["packages/api/.canons/file-types.yaml".to_string()]
            );
            assert_eq!(
                disc.candidate_canons,
                vec!["packages/api/.canons/api-gen-must-be-checked.canon.md".to_string()]
            );

            // Now shadow built-in `rust` -> must fail fast with exit code 2
            std::fs::write(
                ws.path().join("packages/api/.canons/file-types.yaml"),
                "file-types:\n  rust:\n    - allow: \"**/*.rs\"\n",
            )
            .expect("write shadowing file-types.yaml");
            let mut stdin2 = Cursor::new(b"");
            let mut stdout2 = Vec::new();
            let err = run_discover_in_workspace(&args, &mut stdin2, &mut stdout2, ws.path())
                .expect_err("shadowing built-in file-type must fail fast");
            assert_eq!(err.exit_code(), 2);
            assert!(err.to_string().contains("cannot shadow"));
        }
    }
}
