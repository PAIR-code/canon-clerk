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

//! CLI driving adapter for the `canon-clerk apprise` subcommand (`docs/architecture/nodes/apprise.md` §5).

pub(crate) mod guards;
pub(crate) mod render;
pub(crate) mod stages;

use crate::caseload::{Caseload, ScreeningOutcome};
use crate::cli::CliError;
use crate::cli::args::{
    CanonSelectionArgs, CaseloadIoArgs, FilingSourceArgs, GithubIssueArgs, ProviderConfigArgs,
    ProviderTransportArgs, SortOrder,
};
use crate::cli::node_args::{AppriseNodeModelArgs, RejectedUnqualifiedTuningArgs};
use crate::cli::provenance::StageDisposition;
use crate::cli::scheduler::feeders::resolve_closure_validate;
use crate::cli::scheduler::{ClosureBackend, materialize_closure_snapshot};
use crate::cli::screen::screen_disposition_for_outcome;
use crate::cli::survey::SurveyPolicyArgs;
use crate::discover::WorkspaceSnapshot;
use crate::provider::StructuredModelProvider;
use crate::telemetry::TelemetrySession;
use clap::{Args, ValueEnum};
use guards::{
    can_fast_forward_completed_apprisal, enforce_intent_required_guard, validate_apprise_preflight,
};
use render::{
    AppriseThresholds, AppriseWatermarks, finish_zero_candidate_apprisal,
    handle_validation_failure, pre_populated_watermarks, render_apprise_output,
};
use stages::{
    AppriseJitOutcome, execute_jit_survey_configure_screen_and_apprise, resolve_apprise_discover,
    resolve_apprise_intake,
};
use std::collections::BTreeMap;
use std::env;
use std::io::{Read, Write};

const APPRISE_EXAMPLES: &str = "\
Examples:
  # Full-corpus apprisal from design intent alone (defaults to --all-canons):
  canon-clerk apprise --intent \"Refactor auth to round-robin between providers\"

  # Apprise governing canons narrowed to prospective target paths:
  canon-clerk apprise --intent \"Refactor auth to round-robin between providers\" src/auth src/frontend

  # Stream newline-delimited prospective target paths via standard input ('-'):
  git diff origin/main --name-only | canon-clerk apprise --intent \"Rotate auth provider\" -

  # Emit tab-separated compact apprisal lines for shell scripting:
  canon-clerk apprise --intent \"Add CLI output flag\" src/cli --format compact

  # Emit enriched Caseload JSON for AI agent prompt injection:
  canon-clerk apprise --intent \"Add Kafka event bus\" --json

  # Apprise a GitHub Issue directly (Actions `on: issues` or explicit issue number):
  canon-clerk apprise --github-issue
  canon-clerk apprise --github-issue 397 --github-repo PAIR-code/canon-clerk";

/// Output presentation format for `canon-clerk apprise`.
#[derive(ValueEnum, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AppriseFormat {
    /// Human-readable Pipeline Funnel Provenance receipt and Statutory Apprisal summary.
    #[default]
    Stylish,
    /// Full cumulative `Caseload` JSON envelope.
    Json,
    /// Tab-separated (`<canon>\t<status>\t<score>\t<summary>`) one-line-per-canon output.
    Compact,
}

/// Command-line arguments for `canon-clerk apprise`.
#[derive(Args, Debug, Clone, Default, PartialEq)]
#[command(
    about = "Prospective statutory notice: determine governing canons for planned design intent and target scope",
    long_about = "Statutory Apprisal stage of the Caseload DAG (Advisory Track). Executes the guarded [intake, discover, validate, configure, apprise] closure to screen candidate canons against prospective architectural design intent and target scope across bounded concurrent batches before implementation begins.",
    after_help = APPRISE_EXAMPLES
)]
pub struct AppriseArgs {
    #[command(flatten)]
    pub filing: FilingSourceArgs,

    #[command(flatten)]
    pub github_issue: GithubIssueArgs,

    #[command(flatten)]
    pub canons: CanonSelectionArgs,

    #[command(flatten)]
    pub survey: SurveyPolicyArgs,

    /// Upstream `screen` eligibility and kind threshold in `[0.0, 1.0]` (default: `0.5`; env: `CANON_CLERK_SCREEN_THRESHOLD`).
    #[arg(
        long = "screen-threshold",
        value_name = "FLOAT",
        allow_hyphen_values = true,
        help_heading = "Apprisal Options",
        help = "Upstream screen threshold in [0.0, 1.0] (default: 0.5; fallback env: CANON_CLERK_SCREEN_THRESHOLD)"
    )]
    pub screen_threshold: Option<f64>,

    /// Prospective applicability score threshold in `[0.0, 1.0]` (default: `0.5`; env: `CANON_CLERK_APPRISE_THRESHOLD`).
    #[arg(
        long = "apprise-threshold",
        value_name = "FLOAT",
        allow_hyphen_values = true,
        help_heading = "Apprisal Options",
        help = "Prospective applicability threshold in [0.0, 1.0] (default: 0.5; fallback env: CANON_CLERK_APPRISE_THRESHOLD)"
    )]
    pub apprise_threshold: Option<f64>,

    /// Optional maximum candidate canons evaluated per `apprise` model call (default: `25`; env: `CANON_CLERK_APPRISE_BATCH_SIZE`).
    #[arg(
        long = "apprise-batch-size",
        value_name = "COUNT",
        help_heading = "Apprisal Options",
        help = "Maximum candidate canons per apprise model call (fallback env: CANON_CLERK_APPRISE_BATCH_SIZE)"
    )]
    pub apprise_batch_size: Option<usize>,

    /// Optional maximum concurrent in-flight `apprise` model calls when batched (default: `4`; env: `CANON_CLERK_APPRISE_CONCURRENCY`).
    #[arg(
        long = "apprise-concurrency",
        value_name = "COUNT",
        help_heading = "Apprisal Options",
        help = "Maximum concurrent in-flight apprise calls when batched (default: 4; fallback env: CANON_CLERK_APPRISE_CONCURRENCY)"
    )]
    pub apprise_concurrency: Option<usize>,

    #[command(flatten)]
    pub rejected_unqualified: RejectedUnqualifiedTuningArgs,

    /// Hidden capture rejecting out-of-closure `--docket-threshold` (`scheduling.md` §4 Pattern C).
    #[arg(long = "docket-threshold", hide = true, allow_hyphen_values = true)]
    pub rejected_docket_threshold: Option<String>,

    /// Hidden capture rejecting out-of-closure `--admit-threshold` (`scheduling.md` §4 Pattern C).
    #[arg(long = "admit-threshold", hide = true, allow_hyphen_values = true)]
    pub rejected_admit_threshold: Option<String>,

    /// Hidden capture rejecting out-of-closure `--docket-batch-size`.
    #[arg(long = "docket-batch-size", hide = true, allow_hyphen_values = true)]
    pub rejected_docket_batch_size: Option<String>,

    /// Hidden capture rejecting out-of-closure `--docket-concurrency`.
    #[arg(long = "docket-concurrency", hide = true, allow_hyphen_values = true)]
    pub rejected_docket_concurrency: Option<String>,

    #[command(flatten)]
    pub models: AppriseNodeModelArgs,

    #[command(flatten)]
    pub provider: ProviderConfigArgs,

    #[command(flatten)]
    pub transport: ProviderTransportArgs,

    /// Output format (`stylish`, `json`, or `compact`).
    #[arg(
        long = "format",
        value_enum,
        default_value_t = AppriseFormat::Stylish,
        help_heading = "Caseload & Output",
        help = "Format statutory apprisal output"
    )]
    pub format: AppriseFormat,

    /// Presentation ordering for terminal output (`canon`, `score-asc`, or `score-desc`; defaults to `canon` when omitted).
    #[arg(
        long = "sort",
        value_enum,
        default_value_t = SortOrder::Canon,
        help_heading = "Caseload & Output",
        help = "Sort terminal output ('canon', 'score-asc', or 'score-desc')"
    )]
    pub sort: SortOrder,

    #[command(flatten)]
    pub io: CaseloadIoArgs,

    /// Propagated top-level `-v` / `--verbose` flag (`CANON_CLERK_VERBOSE`).
    #[arg(skip)]
    pub verbose: bool,
}

impl Eq for AppriseArgs {}

/// Executes `canon-clerk apprise` hermetically with an explicit [`TelemetrySession`].
pub fn run_apprise_with_telemetry(
    args: &AppriseArgs,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    workspace: &WorkspaceSnapshot,
    env: &BTreeMap<String, String>,
    provider: &dyn StructuredModelProvider,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    run_apprise_core(
        args,
        stdin,
        stdout,
        env,
        ClosureBackend::Hermetic {
            workspace,
            provider,
        },
        telemetry,
    )
}

/// Executes `canon-clerk apprise` hermetically against an in-memory [`WorkspaceSnapshot`],
/// explicit environment map, and hexagonal [`StructuredModelProvider`].
pub fn run_apprise_with_snapshot_and_provider(
    args: &AppriseArgs,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    workspace: &WorkspaceSnapshot,
    env: &BTreeMap<String, String>,
    provider: &dyn StructuredModelProvider,
) -> Result<Caseload, CliError> {
    run_apprise_with_telemetry(
        args,
        stdin,
        stdout,
        workspace,
        env,
        provider,
        &TelemetrySession::noop(),
    )
}

/// Executes `canon-clerk apprise` against the live working directory with an explicit [`TelemetrySession`].
pub fn run_apprise_live_with_telemetry(
    args: &AppriseArgs,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    let cwd = env::current_dir().map_err(|err| {
        CliError::runtime(format!(
            "Failed to determine current working directory: {err}"
        ))
    })?;
    let env_map: BTreeMap<String, String> = env::vars().collect();
    run_apprise_core(
        args,
        stdin,
        stdout,
        &env_map,
        ClosureBackend::LiveDisk {
            workspace_root: &cwd,
        },
        telemetry,
    )
}

/// Executes `canon-clerk apprise` using the current working directory, process environment,
/// and live [`GeminiModelProvider`].
pub fn run_apprise(
    args: &AppriseArgs,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
) -> Result<Caseload, CliError> {
    run_apprise_live_with_telemetry(args, stdin, stdout, &TelemetrySession::noop())
}

fn run_apprise_core(
    args: &AppriseArgs,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    env: &BTreeMap<String, String>,
    backend: ClosureBackend<'_>,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    let (stored_config, thresholds) = validate_apprise_preflight(args, env)?;

    let incoming = args.io.read_caseload(stdin)?;
    let intake_opts = args
        .filing
        .resolve_intake_options_with_issue_and_env(args.github_issue.github_issue, stdin, env)?
        .intake;

    if can_fast_forward_completed_apprisal(args, &intake_opts, incoming.as_ref())
        && let Some(completed) = incoming
    {
        telemetry.finish_pipeline();
        args.io.write_output_caseload(&completed)?;
        let wm = pre_populated_watermarks(thresholds);
        render_apprise_output(args, &completed, &wm, stdout)?;
        return Ok(completed);
    }

    enforce_intent_required_guard(&intake_opts, incoming.as_ref())?;

    let (caseload_after_intake, intake_disp, target_changed) =
        resolve_apprise_intake(&intake_opts, incoming, telemetry)?;

    let (snapshot, inline_canons) =
        materialize_closure_snapshot(&backend, &args.canons, stdin, &caseload_after_intake)?;
    let total_workspace_canons = Some(snapshot.canons.len());

    let (caseload_after_discover, discover_disp) = resolve_apprise_discover(
        &args.canons,
        &inline_canons,
        caseload_after_intake,
        &snapshot,
        target_changed,
        telemetry,
    )?;

    if caseload_after_discover
        .discovery
        .as_ref()
        .is_some_and(|d| d.candidate_canons.is_empty())
    {
        telemetry.finish_pipeline();
        return finish_zero_candidate_apprisal(
            args,
            caseload_after_discover,
            intake_disp,
            total_workspace_canons,
            thresholds,
            stdout,
        );
    }

    let (caseload_after_validate, validate_disp) =
        resolve_closure_validate(caseload_after_discover, &snapshot, telemetry)?;

    if caseload_after_validate
        .validation
        .as_ref()
        .is_some_and(|v| v.has_errors)
    {
        telemetry.finish_pipeline();
        return handle_validation_failure(
            args,
            &caseload_after_validate,
            intake_disp,
            discover_disp,
            total_workspace_canons,
            thresholds,
            stdout,
        );
    }

    let jit = execute_jit_survey_configure_screen_and_apprise(
        args,
        env,
        stored_config,
        thresholds,
        caseload_after_validate,
        &snapshot,
        &backend,
        telemetry,
    )?;
    telemetry.finish_pipeline();

    finalize_apprise_jit_outcome(
        args,
        jit,
        intake_disp,
        discover_disp,
        validate_disp,
        total_workspace_canons,
        thresholds,
        stdout,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal finalizer threading CLI args, JIT outcome, watermarks, thresholds, and stdout"
)]
fn finalize_apprise_jit_outcome(
    args: &AppriseArgs,
    jit: AppriseJitOutcome,
    intake_disp: StageDisposition,
    discover_disp: StageDisposition,
    validate_disp: StageDisposition,
    total_workspace_canons: Option<usize>,
    thresholds: AppriseThresholds,
    stdout: &mut dyn Write,
) -> Result<Caseload, CliError> {
    match jit {
        AppriseJitOutcome::Completed {
            caseload,
            survey_disp,
            configure_disp,
            screen_disp,
        } => {
            args.io.write_output_caseload(&caseload)?;
            let wm = AppriseWatermarks {
                intake: intake_disp,
                discover: discover_disp,
                validate: validate_disp,
                survey: survey_disp,
                configure: configure_disp,
                screen: screen_disp,
                apprise: StageDisposition::Executed,
                total_workspace_canons,
                thresholds,
            };
            render_apprise_output(args, &caseload, &wm, stdout)?;
            Ok(caseload)
        }
        AppriseJitOutcome::ShortCircuitedNonEligible {
            caseload,
            survey_disp,
            configure_disp,
            screen_disp,
        } => {
            args.io.write_output_caseload(&caseload)?;
            let wm = AppriseWatermarks {
                intake: intake_disp,
                discover: discover_disp,
                validate: validate_disp,
                survey: survey_disp,
                configure: configure_disp,
                screen: screen_disp,
                apprise: StageDisposition::SkippedScreenNonEligible,
                total_workspace_canons,
                thresholds,
            };
            render_apprise_output(args, &caseload, &wm, stdout)?;
            Ok(caseload)
        }
        AppriseJitOutcome::HaltedAdversarial {
            caseload,
            survey_disp,
            configure_disp,
            screen_disp,
        } => {
            args.io.write_output_caseload(&caseload)?;
            let wm = AppriseWatermarks {
                intake: intake_disp,
                discover: discover_disp,
                validate: validate_disp,
                survey: survey_disp,
                configure: configure_disp,
                screen: screen_disp,
                apprise: StageDisposition::HaltedScreenAdversarial,
                total_workspace_canons,
                thresholds,
            };
            if args.io.json || args.format != AppriseFormat::Compact {
                render_apprise_output(args, &caseload, &wm, stdout)?;
            }
            let good_faith = caseload
                .screening
                .as_ref()
                .map_or(0.0, |s| s.scores.good_faith);
            let outcome_str = caseload
                .screening
                .as_ref()
                .map_or(ScreeningOutcome::Adversarial.as_str(), |s| {
                    s.outcome.as_str()
                });
            let _ = screen_disposition_for_outcome;
            Err(CliError::runtime(format!(
                "Prospective inquiry screened as `{outcome_str}` (good_faith {good_faith:.2} < {:.2}); halting `apprise` before downstream evaluation.\n  \
                 Hint: Run `canon-clerk screen --json` to inspect `.screening` scores, revise the inquiry if it was flagged in error, or adjust `--screen-threshold <FLOAT>` (`CANON_CLERK_SCREEN_THRESHOLD`).",
                thresholds.screen
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apprise::ENV_APPRISE_THRESHOLD;
    use crate::canon::ParseCanonOptions;
    use crate::caseload::{
        ApprisalStatus, CanonApprisalAssessment, CaseloadApprisal, CaseloadConfig,
        CaseloadDiscovery, CaseloadIntake, DEFAULT_GOOGLE_DISCRIMINATOR_MODEL, DiscoveryMode,
    };
    use crate::cli::{Cli, Commands};
    use crate::configure::ENV_GEMINI_API_KEY;
    use crate::provider::{GenerationRequest, GenerationResponse, ProviderError, TokenUsage};
    use clap::Parser;
    use serde_json::{Value, json};
    use std::io::Cursor;
    use std::sync::Mutex;

    struct StubProvider {
        calls: Mutex<usize>,
        response: Result<Value, ProviderError>,
    }

    impl StubProvider {
        fn succeeding(payload: Value) -> Self {
            Self {
                calls: Mutex::new(0),
                response: Ok(payload),
            }
        }

        fn failing(err: ProviderError) -> Self {
            Self {
                calls: Mutex::new(0),
                response: Err(err),
            }
        }

        fn call_count(&self) -> usize {
            *self.calls.lock().expect("lock calls")
        }
    }

    impl StructuredModelProvider for StubProvider {
        fn generate_structured(
            &self,
            _request: &GenerationRequest,
        ) -> Result<GenerationResponse, ProviderError> {
            panic!("apprise CLI must not invoke generate_structured")
        }

        fn evaluate_decisions(
            &self,
            request: &crate::provider::DecisionRequest,
        ) -> Result<crate::provider::DecisionResponse, ProviderError> {
            *self.calls.lock().expect("lock calls") += 1;
            match &self.response {
                Ok(payload) => {
                    let mut scores = BTreeMap::new();
                    if let Some(items) = payload.get("assessments").and_then(|v| v.as_array()) {
                        for item in items {
                            if let (Some(path), Some(score)) = (
                                item.get("canon_path").and_then(|v| v.as_str()),
                                item.get("apprisal_score").and_then(|v| v.as_f64()),
                            ) {
                                scores.insert(path.to_string(), score);
                            }
                        }
                    }
                    for key in request.questions.keys() {
                        let default_score = match key.as_str() {
                            "good_faith" => 0.96,
                            "in_scope" => 0.92,
                            "actionable" => 0.90,
                            "change_proposal" => 0.91,
                            "bug_report" | "question" => 0.08,
                            k if k.ends_with("::design_constraint") => 0.85,
                            _ => 0.05,
                        };
                        scores.entry(key.clone()).or_insert(default_score);
                    }
                    Ok(crate::provider::DecisionResponse {
                        scores,
                        resolved_model: "gemini-decision-1".to_string(),
                        latency: std::time::Duration::from_millis(82),
                        usage: TokenUsage {
                            prompt_tokens: 320,
                            completion_tokens: 0,
                            reasoning_tokens: 0,
                            total_tokens: 320,
                        },
                    })
                }
                Err(err) => Err(err.clone()),
            }
        }
    }

    fn test_env_with_key() -> BTreeMap<String, String> {
        let mut env = BTreeMap::new();
        env.insert(
            ENV_GEMINI_API_KEY.to_string(),
            "synthetic-apprise-cli-test-key".to_string(),
        );
        env.insert(
            "XDG_CONFIG_HOME".to_string(),
            "/nonexistent-canon-clerk-xdg-dir".to_string(),
        );
        env
    }

    fn valid_snapshot() -> WorkspaceSnapshot {
        let auth_canon = "---\ntrigger-policy-chain:\n  - allow: \"src/auth/**\"\ntags:\n  - auth\n---\nAuthentication caches MUST define an explicit TTL expiration window.\n\nRationale: Prevents unbounded stale token retention across provider rotations.\n";
        let cli_canon = "---\ntrigger-policy-chain:\n  - allow: \"src/cli/**\"\ntags:\n  - cli\n---\nCLI boolean flags MUST use positive polarity.\n\nRationale: Eliminates double-negative operator confusion.\n";
        WorkspaceSnapshot::new()
            .with_file("src/auth/login.rs")
            .with_file("src/cli/app.rs")
            .with_canon_markdown(
                auth_canon,
                &ParseCanonOptions::with_source_ref(
                    ".canons/auth/auth-caches-must-define-ttl-window.md",
                ),
            )
            .with_canon_markdown(
                cli_canon,
                &ParseCanonOptions::with_source_ref(
                    ".canons/cli/cli-flags-must-use-positive-polarity.md",
                ),
            )
    }

    mod cli_argument_parsing_and_threshold_guards {
        use super::*;

        #[test]
        fn test_parses_apprise_subcommand_flags() {
            let cli = Cli::try_parse_from([
                "canon-clerk",
                "apprise",
                "--intent",
                "Rotate auth provider",
                "src/auth",
                "--apprise-threshold",
                "0.65",
                "--apprise-batch-size",
                "15",
                "--apprise-concurrency",
                "3",
                "--apprise-model",
                "google:gemini-2.5-flash-lite",
                "--format",
                "compact",
            ])
            .expect("parse apprise subcommand");

            match cli.command {
                Some(Commands::Apprise(args)) => {
                    assert_eq!(args.filing.intent.as_deref(), Some("Rotate auth provider"));
                    assert_eq!(args.filing.targets, vec!["src/auth".to_string()]);
                    assert_eq!(args.apprise_threshold, Some(0.65));
                    assert_eq!(args.apprise_batch_size, Some(15));
                    assert_eq!(args.apprise_concurrency, Some(3));
                    assert_eq!(
                        args.models.apprise_model.as_deref(),
                        Some("google:gemini-2.5-flash-lite")
                    );
                    assert_eq!(args.format, AppriseFormat::Compact);
                }
                _ => panic!("expected Apprise subcommand"),
            }
        }

        #[test]
        fn test_rejects_unqualified_and_out_of_closure_threshold_and_batching_flags_with_exit_2() {
            let snapshot = valid_snapshot();
            let provider = StubProvider::succeeding(json!({"assessments": []}));

            for (bad_flag, bad_val, expected_hint) in [
                ("--threshold", "0.7", "--apprise-threshold"),
                ("--docket-threshold", "0.7", "--apprise-threshold"),
                ("--admit-threshold", "0.7", "--apprise-threshold"),
                ("--docket-batch-size", "15", "--apprise-batch-size"),
                ("--docket-concurrency", "4", "--apprise-concurrency"),
                ("--max-canons-per-call", "12", "--apprise-batch-size"),
                ("--max-concurrent-calls", "2", "--apprise-concurrency"),
                ("--model", "google:gemini-4-hydrogen", "--apprise-model"),
                (
                    "--docket-model",
                    "google:gemini-4-hydrogen",
                    "--apprise-model",
                ),
                (
                    "--screener-model",
                    "google:gemini-4-hydrogen",
                    "--apprise-model",
                ),
            ] {
                let cli = Cli::try_parse_from([
                    "canon-clerk",
                    "apprise",
                    "--intent",
                    "Test",
                    "src/auth",
                    bad_flag,
                    bad_val,
                ])
                .expect("parse hidden rejected flag");
                let Some(Commands::Apprise(args)) = cli.command else {
                    panic!("expected Apprise");
                };
                let mut stdin = Cursor::new(b"");
                let mut stdout = Vec::new();
                let err = run_apprise_with_snapshot_and_provider(
                    &args,
                    &mut stdin,
                    &mut stdout,
                    &snapshot,
                    &test_env_with_key(),
                    &provider,
                )
                .expect_err("must reject invalid threshold/batching flag");
                assert_eq!(err.exit_code(), 2);
                assert!(
                    err.to_string().contains(expected_hint),
                    "error for {bad_flag} must point to {expected_hint}, got: {err}"
                );
            }
        }

        #[test]
        fn test_validates_apprise_batch_size_and_concurrency_flags_and_env() {
            let snapshot = valid_snapshot();
            let provider = StubProvider::succeeding(json!({"assessments": []}));
            let base_args = AppriseArgs {
                filing: FilingSourceArgs {
                    intent: Some("Test".to_string()),
                    targets: vec!["src/auth".to_string()],
                    ..FilingSourceArgs::default()
                },
                ..AppriseArgs::default()
            };

            for bad_args in [
                AppriseArgs {
                    apprise_batch_size: Some(0),
                    ..base_args.clone()
                },
                AppriseArgs {
                    apprise_concurrency: Some(0),
                    ..base_args.clone()
                },
            ] {
                let err = run_apprise_with_snapshot_and_provider(
                    &bad_args,
                    &mut Cursor::new(b""),
                    &mut Vec::new(),
                    &snapshot,
                    &test_env_with_key(),
                    &provider,
                )
                .expect_err("zero batch/concurrency flag must fail with exit 2");
                assert_eq!(err.exit_code(), 2);
                assert!(err.to_string().contains("Hint:"));
            }

            for env_key in [
                crate::apprise::ENV_APPRISE_BATCH_SIZE,
                "CANON_CLERK_MAX_CANONS_PER_CALL",
                crate::apprise::ENV_APPRISE_CONCURRENCY,
                "CANON_CLERK_MAX_CONCURRENT_CALLS",
            ] {
                let mut zero_env = test_env_with_key();
                zero_env.insert(env_key.to_string(), "0".to_string());
                let err = run_apprise_with_snapshot_and_provider(
                    &base_args,
                    &mut Cursor::new(b""),
                    &mut Vec::new(),
                    &snapshot,
                    &zero_env,
                    &provider,
                )
                .expect_err("zero env batch/concurrency must fail with exit 2");
                assert_eq!(err.exit_code(), 2);
                assert!(err.to_string().contains("Hint:"));
            }
        }

        #[test]
        fn test_rejects_out_of_range_and_malformed_thresholds_via_flag_or_env() {
            let snapshot = valid_snapshot();
            let provider = StubProvider::succeeding(json!({"assessments": []}));

            for bad_val in [-0.1, 1.5, f64::NAN, f64::INFINITY] {
                let args = AppriseArgs {
                    filing: FilingSourceArgs {
                        intent: Some("Test".to_string()),
                        targets: vec!["src/auth".to_string()],
                        ..FilingSourceArgs::default()
                    },
                    apprise_threshold: Some(bad_val),
                    ..AppriseArgs::default()
                };
                let err = run_apprise_with_snapshot_and_provider(
                    &args,
                    &mut Cursor::new(b""),
                    &mut Vec::new(),
                    &snapshot,
                    &test_env_with_key(),
                    &provider,
                )
                .expect_err("out-of-range flag threshold must fail");
                assert_eq!(err.exit_code(), 2);
                assert!(err.to_string().contains("Hint:"));
            }

            let mut bad_env = test_env_with_key();
            bad_env.insert(ENV_APPRISE_THRESHOLD.to_string(), "not-a-float".to_string());
            let args = AppriseArgs {
                filing: FilingSourceArgs {
                    intent: Some("Test".to_string()),
                    targets: vec!["src/auth".to_string()],
                    ..FilingSourceArgs::default()
                },
                ..AppriseArgs::default()
            };
            let env_err = run_apprise_with_snapshot_and_provider(
                &args,
                &mut Cursor::new(b""),
                &mut Vec::new(),
                &snapshot,
                &bad_env,
                &provider,
            )
            .expect_err("malformed env threshold must fail");
            assert_eq!(env_err.exit_code(), 2);
            assert!(env_err.to_string().contains(ENV_APPRISE_THRESHOLD));
        }
    }

    mod intent_guard_and_lazy_scheduling {
        use super::*;

        #[test]
        fn test_intent_guard_fails_with_exit_2_when_intent_missing_or_blank() {
            let snapshot = valid_snapshot();
            let provider = StubProvider::succeeding(json!({"assessments": []}));

            // 1. Naked invocation (missing intent and scope)
            let naked_err = run_apprise_with_snapshot_and_provider(
                &AppriseArgs::default(),
                &mut Cursor::new(b""),
                &mut Vec::new(),
                &snapshot,
                &BTreeMap::new(),
                &provider,
            )
            .expect_err("naked apprise must fail");
            assert_eq!(naked_err.exit_code(), 2);
            assert!(naked_err.to_string().contains("--intent"));
            assert!(naked_err.to_string().contains("Hint:"));

            // 2. Target paths WITHOUT intent
            let targets_only = AppriseArgs {
                filing: FilingSourceArgs {
                    targets: vec!["src/auth".to_string()],
                    ..FilingSourceArgs::default()
                },
                ..AppriseArgs::default()
            };
            let intent_err = run_apprise_with_snapshot_and_provider(
                &targets_only,
                &mut Cursor::new(b""),
                &mut Vec::new(),
                &snapshot,
                &BTreeMap::new(),
                &provider,
            )
            .expect_err("targets without intent must fail");
            assert_eq!(intent_err.exit_code(), 2);
            assert!(intent_err.to_string().contains("--intent"));

            // 3. Blank whitespace intent with targets
            let blank_with_targets = AppriseArgs {
                filing: FilingSourceArgs {
                    intent: Some("   ".to_string()),
                    targets: vec!["src/auth".to_string()],
                    ..FilingSourceArgs::default()
                },
                ..AppriseArgs::default()
            };
            let blank_err = run_apprise_with_snapshot_and_provider(
                &blank_with_targets,
                &mut Cursor::new(b""),
                &mut Vec::new(),
                &snapshot,
                &BTreeMap::new(),
                &provider,
            )
            .expect_err("blank intent with targets must fail");
            assert_eq!(blank_err.exit_code(), 2);

            // 4. Blank whitespace intent without targets
            let blank_only = AppriseArgs {
                filing: FilingSourceArgs {
                    intent: Some("  \t\n ".to_string()),
                    ..FilingSourceArgs::default()
                },
                ..AppriseArgs::default()
            };
            let blank_only_err = run_apprise_with_snapshot_and_provider(
                &blank_only,
                &mut Cursor::new(b""),
                &mut Vec::new(),
                &snapshot,
                &BTreeMap::new(),
                &provider,
            )
            .expect_err("blank intent without scope must fail");
            assert_eq!(blank_only_err.exit_code(), 2);
            assert_eq!(provider.call_count(), 0);
        }

        #[test]
        fn test_intent_without_scope_defaults_to_all_canons_and_preserves_explicit_scope() {
            let snapshot = valid_snapshot();
            let env = test_env_with_key();
            let payload = json!({
                "assessments": [
                    {
                        "canon_path": ".canons/auth/auth-caches-must-define-ttl-window.md",
                        "apprisal_score": 0.88
                    },
                    {
                        "canon_path": ".canons/cli/cli-flags-must-use-positive-polarity.md",
                        "apprisal_score": 0.22
                    }
                ]
            });

            // 1. Intent alone defaults to all-canons discovery and surfaces mode in stylish & JSON
            let provider = StubProvider::succeeding(payload);
            let intent_only = AppriseArgs {
                filing: FilingSourceArgs {
                    intent: Some("Add auth token cache".to_string()),
                    ..FilingSourceArgs::default()
                },
                format: AppriseFormat::Stylish,
                ..AppriseArgs::default()
            };
            let mut stylish_out = Vec::new();
            let caseload = run_apprise_with_snapshot_and_provider(
                &intent_only,
                &mut Cursor::new(b""),
                &mut stylish_out,
                &snapshot,
                &env,
                &provider,
            )
            .expect("intent without explicit scope must default to all-canons");

            let discovery = caseload.discovery.as_ref().expect("discovery populated");
            assert_eq!(discovery.mode, DiscoveryMode::AllCanons);
            assert_eq!(discovery.candidate_canons.len(), 2);
            assert_eq!(provider.call_count(), 3);

            let stylish_text = String::from_utf8(stylish_out).expect("utf8");
            assert!(
                stylish_text.contains("prospective design intent ingested"),
                "expected intent-only intake provenance, got:\n{stylish_text}"
            );
            assert!(
                stylish_text.contains("2 candidate canon(s) matched (all-canons)"),
                "expected all-canons discovery provenance, got:\n{stylish_text}"
            );

            // Verify JSON output carries `.discovery.mode == "all-canons"`
            let mut json_out = Vec::new();
            let json_args = AppriseArgs {
                io: CaseloadIoArgs {
                    json: true,
                    ..CaseloadIoArgs::default()
                },
                ..intent_only
            };
            run_apprise_with_snapshot_and_provider(
                &json_args,
                &mut Cursor::new(b""),
                &mut json_out,
                &snapshot,
                &env,
                &provider,
            )
            .expect("json intent-only apprise");
            let json_val: Value = serde_json::from_slice(&json_out).expect("valid json");
            assert_eq!(json_val["discovery"]["mode"], json!("all-canons"));

            // 2. Explicit target scope (`src/cli`) preserves triggered scoped discovery
            let scoped_args = AppriseArgs {
                filing: FilingSourceArgs {
                    intent: Some("Add CLI flag".to_string()),
                    targets: vec!["src/cli".to_string()],
                    ..FilingSourceArgs::default()
                },
                ..AppriseArgs::default()
            };
            let scoped_caseload = run_apprise_with_snapshot_and_provider(
                &scoped_args,
                &mut Cursor::new(b""),
                &mut Vec::new(),
                &snapshot,
                &env,
                &provider,
            )
            .expect("explicit target scope apprise");
            let scoped_disc = scoped_caseload.discovery.as_ref().expect("discovery");
            assert_eq!(scoped_disc.mode, DiscoveryMode::Triggered);
            assert_eq!(
                scoped_disc.candidate_canons,
                vec![".canons/cli/cli-flags-must-use-positive-polarity.md".to_string()]
            );

            // 3. Explicit `--canon <GLOB>` narrows the candidate sweep
            let canon_glob_args = AppriseArgs {
                filing: FilingSourceArgs {
                    intent: Some("Add CLI flag".to_string()),
                    ..FilingSourceArgs::default()
                },
                canons: CanonSelectionArgs {
                    canon: vec![".canons/cli/**".to_string()],
                    ..CanonSelectionArgs::default()
                },
                ..AppriseArgs::default()
            };
            let mut glob_out = Vec::new();
            let glob_caseload = run_apprise_with_snapshot_and_provider(
                &canon_glob_args,
                &mut Cursor::new(b""),
                &mut glob_out,
                &snapshot,
                &env,
                &provider,
            )
            .expect("explicit --canon glob apprise");
            let glob_disc = glob_caseload.discovery.as_ref().expect("discovery");
            assert_eq!(glob_disc.mode, DiscoveryMode::AllCanons);
            assert_eq!(
                glob_disc.candidate_canons,
                vec![".canons/cli/cli-flags-must-use-positive-polarity.md".to_string()]
            );
            let glob_text = String::from_utf8(glob_out).expect("utf8");
            assert!(
                glob_text.contains("1 candidate canon(s) matched (all-canons; 1 excluded)"),
                "expected filtered all-canons provenance, got:\n{glob_text}"
            );
        }

        #[test]
        fn test_zero_candidate_run_exits_0_without_gemini_api_key_or_validate() {
            // Add a malformed canon outside the triggered path so we prove `validate` is ALSO skipped on 0 candidates!
            let broken_docs_canon = "---\ntrigger-policy-chain:\n  - allow: \"docs/**\"\n---\nlowercase must keyword violates rfc 2119 lint.\n";
            let snapshot = valid_snapshot().with_canon_markdown(
                broken_docs_canon,
                &ParseCanonOptions::with_source_ref(".canons/docs/broken-canon.md"),
            );
            let provider = StubProvider::failing(ProviderError::missing_api_key_for_slug("google"));

            let args = AppriseArgs {
                filing: FilingSourceArgs {
                    intent: Some("Add README typo fix in untriggered scripts dir".to_string()),
                    targets: vec!["scripts/release.sh".to_string()],
                    ..FilingSourceArgs::default()
                },
                ..AppriseArgs::default()
            };
            let mut stdout = Vec::new();

            // Notice empty env: NO GEMINI_API_KEY!
            let caseload = run_apprise_with_snapshot_and_provider(
                &args,
                &mut Cursor::new(b""),
                &mut stdout,
                &snapshot,
                &BTreeMap::new(),
                &provider,
            )
            .expect("0-candidate apprisal must succeed with exit 0 and zero credentials");

            assert_eq!(provider.call_count(), 0);
            assert!(caseload.validation.is_none(), "validate must be skipped");
            assert!(caseload.config.is_none(), "configure must be skipped");
            assert_eq!(caseload.apprisal, Some(CaseloadApprisal::default()));

            let rendered = String::from_utf8(stdout).expect("utf8");
            assert!(rendered.contains("Pipeline Provenance:"));
            assert!(rendered.contains("0 candidate canons matched"));
            assert!(rendered.contains("(fast-forward: zero candidate canons)"));
        }

        #[test]
        fn test_invalid_candidate_canon_exits_1_before_checking_gemini_api_key() {
            let malformed_canon = "---\ntrigger-policy-chain:\n  - allow: \"src/auth/**\"\nunknown_key: true\n---\nAuth caches must expire.\n";
            let snapshot = WorkspaceSnapshot::new()
                .with_file("src/auth/login.rs")
                .with_canon_markdown(
                    malformed_canon,
                    &ParseCanonOptions::with_source_ref(".canons/auth/bad-canon.md"),
                );
            let provider = StubProvider::failing(ProviderError::missing_api_key_for_slug("google"));

            let args = AppriseArgs {
                filing: FilingSourceArgs {
                    intent: Some("Refactor auth cache".to_string()),
                    targets: vec!["src/auth".to_string()],
                    ..FilingSourceArgs::default()
                },
                ..AppriseArgs::default()
            };
            let mut stdout = Vec::new();

            // Empty env (no GEMINI_API_KEY) — must still exit 1 on validation error, NOT exit 2!
            let err = run_apprise_with_snapshot_and_provider(
                &args,
                &mut Cursor::new(b""),
                &mut stdout,
                &snapshot,
                &BTreeMap::new(),
                &provider,
            )
            .expect_err("malformed candidate canon must fail with exit 1");

            assert_eq!(err.exit_code(), 1);
            assert!(err.to_string().contains("Hint:"));
            assert_eq!(provider.call_count(), 0);

            let rendered = String::from_utf8(stdout).expect("utf8");
            assert!(rendered.contains("✗ validate"));
            assert!(rendered.contains("(fast-forward: canon validation failed)"));
        }
    }

    mod execution_formats_and_fast_forwarding {
        use super::*;

        fn canned_assessments_payload() -> Value {
            json!({
                "assessments": [
                    {
                        "canon_path": ".canons/cli/cli-flags-must-use-positive-polarity.md",
                        "apprisal_summary": "No CLI flags are introduced or modified.",
                        "apprisal_score": 0.12
                    },
                    {
                        "canon_path": ".canons/auth/auth-caches-must-define-ttl-window.md",
                        "apprisal_summary": "Planned provider cache requires an explicit TTL window.",
                        "apprisal_score": 0.93
                    }
                ]
            })
        }

        #[test]
        fn test_stylish_compact_and_json_formats_with_stdin_targets_and_env_threshold() {
            let snapshot = valid_snapshot();
            let provider = StubProvider::succeeding(canned_assessments_payload());
            let mut env = test_env_with_key();
            env.insert(ENV_APPRISE_THRESHOLD.to_string(), "0.60".to_string());

            // 1. Stylish format reading newline-delimited target paths from positional '-'
            let stylish_args = AppriseArgs {
                filing: FilingSourceArgs {
                    intent: Some("Add auth token cache".to_string()),
                    targets: vec!["-".to_string()],
                    ..FilingSourceArgs::default()
                },
                format: AppriseFormat::Stylish,
                ..AppriseArgs::default()
            };
            let mut stylish_out = Vec::new();
            let caseload = run_apprise_with_snapshot_and_provider(
                &stylish_args,
                &mut Cursor::new(b"src/auth/login.rs\nsrc/cli/app.rs\n"),
                &mut stylish_out,
                &snapshot,
                &env,
                &provider,
            )
            .expect("stylish apprise");

            let stylish_text = String::from_utf8(stylish_out).expect("utf8");
            assert!(stylish_text.contains("Pipeline Provenance:"));
            assert!(stylish_text.contains("✓ intake"));
            assert!(stylish_text.contains("✓ discover"));
            assert!(stylish_text.contains("✓ validate"));
            assert!(stylish_text.contains("✓ configure"));
            assert!(stylish_text.contains(
                "✓ apprise   : 1 canon(s) applicable (1 salient, 0 baseline, 1 dismissed, threshold 0.60)"
            ));
            assert!(stylish_text.contains(
                "Statutory Apprisal (1 applicable: 1 salient, 0 baseline; 1 dismissed):"
            ));
            assert!(stylish_text.contains(
                ".canons/auth/auth-caches-must-define-ttl-window.md [salient] [score: 0.93]"
            ));
            assert!(!stylish_text.contains("cli-flags-must-use-positive-polarity.md [score:"));

            // 2. Compact format (`<canon>\t<status>\t<score>\t<summary>`)
            let compact_args = AppriseArgs {
                filing: FilingSourceArgs {
                    intent: Some("Add auth token cache".to_string()),
                    targets: vec![
                        "src/auth/login.rs".to_string(),
                        "src/cli/app.rs".to_string(),
                    ],
                    ..FilingSourceArgs::default()
                },
                format: AppriseFormat::Compact,
                ..AppriseArgs::default()
            };
            let mut compact_out = Vec::new();
            run_apprise_with_snapshot_and_provider(
                &compact_args,
                &mut Cursor::new(b""),
                &mut compact_out,
                &snapshot,
                &env,
                &provider,
            )
            .expect("compact apprise");
            let compact_text = String::from_utf8(compact_out).expect("utf8");
            let lines: Vec<&str> = compact_text.lines().collect();
            assert_eq!(lines.len(), 2);
            assert!(lines[0].starts_with(
                ".canons/auth/auth-caches-must-define-ttl-window.md\tapplicable\t0.93\t"
            ));
            assert!(lines[1].starts_with(
                ".canons/cli/cli-flags-must-use-positive-polarity.md\tdismissed\t0.12\t"
            ));

            // 3. JSON output via `--json`
            let json_args = AppriseArgs {
                io: CaseloadIoArgs {
                    json: true,
                    ..CaseloadIoArgs::default()
                },
                ..compact_args
            };
            let mut json_out = Vec::new();
            run_apprise_with_snapshot_and_provider(
                &json_args,
                &mut Cursor::new(b""),
                &mut json_out,
                &snapshot,
                &env,
                &provider,
            )
            .expect("json apprise");
            let decoded: Caseload = serde_json::from_slice(&json_out).expect("valid Caseload JSON");
            assert_eq!(decoded, caseload);
        }

        #[test]
        fn test_caseload_fast_forwarding_and_provider_error_mapping() {
            let snapshot = valid_snapshot();

            // A. Pre-populated `.apprisal` fast-forwards completely without credentials or model calls
            let mut assessments = BTreeMap::new();
            assessments.insert(
                ".canons/auth/auth-caches-must-define-ttl-window.md".to_string(),
                CanonApprisalAssessment::new("Cached upstream.", 0.88, ApprisalStatus::Applicable),
            );
            let completed_upstream = Caseload::new()
                .with_intake(CaseloadIntake {
                    intent: Some("Cached intent".to_string()),
                    target_paths: vec!["src/auth".to_string()],
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery {
                    candidate_canons: vec![
                        ".canons/auth/auth-caches-must-define-ttl-window.md".to_string(),
                    ],
                    ..CaseloadDiscovery::default()
                })
                .with_config(CaseloadConfig::default())
                .with_apprisal(CaseloadApprisal {
                    assessments,
                    ..CaseloadApprisal::default()
                });
            let raw_completed =
                serde_json::to_vec(&completed_upstream).expect("serialize upstream");

            let ff_provider =
                StubProvider::failing(ProviderError::missing_api_key_for_slug("google"));
            let ff_args = AppriseArgs {
                io: CaseloadIoArgs {
                    caseload: Some("-".to_string()),
                    json: true,
                    ..CaseloadIoArgs::default()
                },
                ..AppriseArgs::default()
            };
            let ff_result = run_apprise_with_snapshot_and_provider(
                &ff_args,
                &mut Cursor::new(raw_completed),
                &mut Vec::new(),
                &snapshot,
                &BTreeMap::new(),
                &ff_provider,
            )
            .expect("pre-populated apprisal must fast-forward without API key");
            assert_eq!(ff_result, completed_upstream);
            assert_eq!(ff_provider.call_count(), 0);

            // B. Missing credentials or upstream provider errors map to exit code 2
            let active_args = AppriseArgs {
                filing: FilingSourceArgs {
                    intent: Some("Rotate auth provider".to_string()),
                    targets: vec!["src/auth".to_string()],
                    ..FilingSourceArgs::default()
                },
                ..AppriseArgs::default()
            };
            let no_key_err = run_apprise_with_snapshot_and_provider(
                &active_args,
                &mut Cursor::new(b""),
                &mut Vec::new(),
                &snapshot,
                &BTreeMap::new(),
                &ff_provider,
            )
            .expect_err("missing GEMINI_API_KEY when candidates exist must exit 2");
            assert_eq!(no_key_err.exit_code(), 2);
            assert!(no_key_err.to_string().contains(ENV_GEMINI_API_KEY));

            let net_fail_provider = StubProvider::failing(ProviderError::Timeout {
                model_specifier: DEFAULT_GOOGLE_DISCRIMINATOR_MODEL.to_string(),
                timeout: std::time::Duration::from_secs(60),
            });
            let provider_err = run_apprise_with_snapshot_and_provider(
                &active_args,
                &mut Cursor::new(b""),
                &mut Vec::new(),
                &snapshot,
                &test_env_with_key(),
                &net_fail_provider,
            )
            .expect_err("provider timeout must map to exit 2");
            assert_eq!(provider_err.exit_code(), 2);
            assert!(provider_err.to_string().contains("timed out"));
        }

        #[test]
        fn test_generative_model_on_apprise_cli_exits_2_with_discriminator_hint() {
            let snapshot = valid_snapshot();
            let mut active_args = AppriseArgs {
                filing: FilingSourceArgs {
                    intent: Some("Rotate auth provider".to_string()),
                    targets: vec!["src/auth".to_string()],
                    ..FilingSourceArgs::default()
                },
                ..AppriseArgs::default()
            };
            active_args.models.apprise_model = Some("google:gemini-4-hydrogen".to_string());

            let provider = StubProvider::succeeding(json!({ "assessments": [] }));
            let err = run_apprise_with_snapshot_and_provider(
                &active_args,
                &mut Cursor::new(b""),
                &mut Vec::new(),
                &snapshot,
                &test_env_with_key(),
                &provider,
            )
            .expect_err("generator model on apprise must exit 2");
            assert_eq!(err.exit_code(), 2);
            let msg = err.to_string();
            assert!(msg.contains("google:gemini-decision-2"));
            assert!(msg.contains("typesafe:jev-latest"));
            assert!(msg.contains("local:kev-4b"));
            assert_eq!(provider.call_count(), 0);
        }
    }

    mod telemetry_instrumentation {
        use super::*;
        use crate::caseload::CaseloadValidation;
        use crate::telemetry::{
            PipelineStage, RecordingTelemetrySink, SteppingTelemetryClock, TelemetryEvent,
        };

        #[test]
        fn test_full_apprise_closure_emits_ordered_events_thoughts_tokens_and_preserves_caseload() {
            let snapshot = valid_snapshot();
            let env = test_env_with_key();
            let payload = json!({
                "assessments": [
                    {
                        "canon_path": ".canons/auth/auth-caches-must-define-ttl-window.md",
                        "apprisal_summary": "Planned provider cache requires TTL.",
                        "apprisal_score": 0.91
                    }
                ]
            });
            let provider = StubProvider::succeeding(payload);

            let args = AppriseArgs {
                filing: FilingSourceArgs {
                    intent: Some("Add auth token cache".to_string()),
                    targets: vec!["src/auth/login.rs".to_string()],
                    ..FilingSourceArgs::default()
                },
                io: CaseloadIoArgs {
                    json: true,
                    ..CaseloadIoArgs::default()
                },
                ..AppriseArgs::default()
            };

            let mut baseline_stdout = Vec::new();
            run_apprise_with_snapshot_and_provider(
                &args,
                &mut Cursor::new(b""),
                &mut baseline_stdout,
                &snapshot,
                &env,
                &provider,
            )
            .expect("baseline apprise");

            let sink = RecordingTelemetrySink::new();
            let clock = SteppingTelemetryClock::new(1_767_225_600_000, 10);
            let session = TelemetrySession::new(&sink, &clock);
            let mut instrumented_stdout = Vec::new();
            run_apprise_with_telemetry(
                &args,
                &mut Cursor::new(b""),
                &mut instrumented_stdout,
                &snapshot,
                &env,
                &provider,
                &session,
            )
            .expect("instrumented apprise");

            // Substantive Caseload JSON on stdout MUST be bit-for-bit identical and free of telemetry
            assert_eq!(instrumented_stdout, baseline_stdout);
            let json_text = String::from_utf8(instrumented_stdout).expect("utf8 json");
            assert!(!json_text.contains("duration_ms"));
            assert!(!json_text.contains("total_tokens"));
            assert!(!json_text.contains("timestamp"));

            let stages_and_kinds: Vec<String> = sink
                .events()
                .iter()
                .map(summarize_telemetry_event)
                .collect();

            assert_eq!(
                stages_and_kinds,
                vec![
                    "start:intake",
                    "finish:intake:0",
                    "start:discover",
                    "finish:discover:0",
                    "start:validate",
                    "finish:validate:0",
                    "start:survey",
                    "finish:survey:0",
                    "start:configure",
                    "finish:configure:0",
                    "start:screen",
                    "call:screen:320",
                    "finish:screen:320",
                    "start:apprise",
                    "call:apprise:320",
                    "progress:apprise:1/1",
                    "call:apprise:320",
                    "progress:apprise:1/1",
                    "finish:apprise:640",
                    "pipeline:960",
                ]
            );
        }

        fn summarize_telemetry_event(ev: &TelemetryEvent) -> String {
            match ev {
                TelemetryEvent::StageStart { stage, .. } => format!("start:{stage}"),
                TelemetryEvent::StageProgress {
                    stage,
                    completed,
                    total,
                    ..
                } => format!("progress:{stage}:{completed}/{total}"),
                TelemetryEvent::Thought { stage, delta } => format!("thought:{stage}:{delta}"),
                TelemetryEvent::ModelCall { stage, usage, .. } => {
                    format!("call:{stage}:{}", usage.total_tokens)
                }
                TelemetryEvent::ProviderRetry {
                    stage,
                    attempt,
                    wait_ms,
                    ..
                } => format!("retry:{stage}:{attempt}:{wait_ms}"),
                TelemetryEvent::StageFinish { stage, usage, .. } => {
                    format!("finish:{stage}:{}", usage.map_or(0, |u| u.total_tokens))
                }
                TelemetryEvent::PipelineFinish { total_tokens, .. } => {
                    format!("pipeline:{total_tokens}")
                }
            }
        }

        #[test]
        fn test_fast_forwarded_stages_are_omitted_from_telemetry() {
            let snapshot = valid_snapshot();
            let env = test_env_with_key();
            let provider = StubProvider::succeeding(json!({
                "assessments": [
                    {
                        "canon_path": ".canons/auth/auth-caches-must-define-ttl-window.md",
                        "apprisal_summary": "Applicable.",
                        "apprisal_score": 0.85
                    }
                ]
            }));

            let upstream = Caseload::new()
                .with_intake(CaseloadIntake {
                    intent: Some("Cached intent".to_string()),
                    target_paths: vec!["src/auth/login.rs".to_string()],
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery {
                    candidate_canons: vec![
                        ".canons/auth/auth-caches-must-define-ttl-window.md".to_string(),
                    ],
                    ..CaseloadDiscovery::default()
                })
                .with_validation(CaseloadValidation::default())
                .with_survey(crate::caseload::CaseloadSurvey::default())
                .with_config(CaseloadConfig::default())
                .with_screening(crate::caseload::CaseloadScreening::from_scores(
                    crate::caseload::ScreeningScores {
                        good_faith: 0.96,
                        in_scope: None,
                        actionable: 0.90,
                        bug_report: 0.08,
                        change_proposal: 0.92,
                        question: 0.05,
                    },
                    false,
                    0.5,
                ));
            let raw_upstream = serde_json::to_vec(&upstream).expect("serialize upstream");

            let ff_sink = RecordingTelemetrySink::new();
            let ff_clock = SteppingTelemetryClock::new(1_767_225_600_000, 5);
            let ff_session = TelemetrySession::new(&ff_sink, &ff_clock);
            let ff_args = AppriseArgs {
                io: CaseloadIoArgs {
                    caseload: Some("-".to_string()),
                    json: true,
                    ..CaseloadIoArgs::default()
                },
                ..AppriseArgs::default()
            };
            run_apprise_with_telemetry(
                &ff_args,
                &mut Cursor::new(raw_upstream),
                &mut Vec::new(),
                &snapshot,
                &env,
                &provider,
                &ff_session,
            )
            .expect("fast-forwarded upstream stages");

            let ff_summary: Vec<String> = ff_sink
                .events()
                .iter()
                .map(summarize_telemetry_event)
                .collect();
            assert_eq!(
                ff_summary,
                vec![
                    "start:apprise",
                    "call:apprise:320",
                    "progress:apprise:1/1",
                    "call:apprise:320",
                    "progress:apprise:1/1",
                    "finish:apprise:640",
                    "pipeline:640",
                ]
            );
        }

        #[test]
        fn test_zero_candidate_short_circuit_omits_downstream_stages_from_telemetry() {
            let snapshot = valid_snapshot();
            let provider = StubProvider::failing(ProviderError::missing_api_key_for_slug("google"));
            let sc_sink = RecordingTelemetrySink::new();
            let sc_clock = SteppingTelemetryClock::new(1_767_225_600_000, 5);
            let sc_session = TelemetrySession::new(&sc_sink, &sc_clock);
            let sc_args = AppriseArgs {
                filing: FilingSourceArgs {
                    intent: Some("Update docs".to_string()),
                    targets: vec!["docs/readme.md".to_string()],
                    ..FilingSourceArgs::default()
                },
                ..AppriseArgs::default()
            };
            run_apprise_with_telemetry(
                &sc_args,
                &mut Cursor::new(b""),
                &mut Vec::new(),
                &snapshot,
                &BTreeMap::new(),
                &provider,
                &sc_session,
            )
            .expect("zero-candidate short-circuit");

            let sc_stages: Vec<PipelineStage> = sc_sink
                .events()
                .into_iter()
                .filter_map(|e| match e {
                    TelemetryEvent::StageStart { stage, .. } => Some(stage),
                    _ => None,
                })
                .collect();
            assert_eq!(
                sc_stages,
                vec![PipelineStage::Intake, PipelineStage::Discover]
            );
        }

        use crate::provider::{DecisionRequest, DecisionResponse};

        struct DualModeAppriseProbe {
            gen_batch_sizes: Mutex<Vec<usize>>,
            dec_batch_sizes: Mutex<Vec<usize>>,
        }

        impl StructuredModelProvider for DualModeAppriseProbe {
            fn generate_structured(
                &self,
                request: &GenerationRequest,
            ) -> Result<GenerationResponse, ProviderError> {
                let mut assessments = Vec::new();
                for line in request.user_prompt.lines() {
                    if let Some(rest) = line.strip_prefix("### Canon: `")
                        && let Some(canon_ref) = rest.strip_suffix('`')
                    {
                        assessments.push(json!({
                            "canon_path": canon_ref,
                            "apprisal_summary": "Applicable.",
                            "apprisal_score": 0.80
                        }));
                    }
                }
                self.gen_batch_sizes
                    .lock()
                    .expect("lock")
                    .push(assessments.len());
                Ok(GenerationResponse {
                    payload: json!({ "assessments": assessments }),
                    thoughts: Vec::new(),
                    usage: TokenUsage::default(),
                    latency: std::time::Duration::from_millis(10),
                    resolved_model: "gemini-4-hydrogen".to_string(),
                })
            }

            fn evaluate_decisions(
                &self,
                request: &DecisionRequest,
            ) -> Result<DecisionResponse, ProviderError> {
                self.dec_batch_sizes
                    .lock()
                    .expect("lock")
                    .push(request.questions.len());
                let scores = request
                    .questions
                    .keys()
                    .map(|k| (k.clone(), 0.80))
                    .collect();
                Ok(DecisionResponse {
                    scores,
                    resolved_model: "jev-1.14.0".to_string(),
                    latency: std::time::Duration::from_millis(10),
                    usage: TokenUsage::default(),
                })
            }
        }

        #[test]
        fn test_cli_batches_60_canons_by_paradigm_and_budget_profile() {
            use crate::configure::ENV_TYPESAFE_API_KEY;

            let mut ws = WorkspaceSnapshot::new().with_file("src/auth/login.rs");
            for i in 0..60 {
                let canon_ref = format!(".canons/auth/rule-{i:03}.md");
                ws = ws.with_canon_markdown(
                    &format!("---\ntrigger-policy-chain:\n  - allow: \"src/auth/**\"\n---\n# Rule {i}\n\nRule {i} MUST hold.\n"),
                    &ParseCanonOptions::with_source_ref(&canon_ref),
                );
            }

            let probe = DualModeAppriseProbe {
                gen_batch_sizes: Mutex::new(Vec::new()),
                dec_batch_sizes: Mutex::new(Vec::new()),
            };

            let base_args = AppriseArgs {
                filing: FilingSourceArgs {
                    intent: Some("Refactor auth login".to_string()),
                    targets: vec!["src/auth/login.rs".to_string()],
                    ..FilingSourceArgs::default()
                },
                io: CaseloadIoArgs {
                    json: true,
                    ..CaseloadIoArgs::default()
                },
                ..AppriseArgs::default()
            };

            // 1. Unpinned GEMINI_API_KEY selects google:gemini-decision-1 and evaluates all 60 in 1 pass (256-noul budget)
            let unpinned_google_env = BTreeMap::from([
                (
                    ENV_GEMINI_API_KEY.to_string(),
                    "test-gemini-key".to_string(),
                ),
                (
                    "XDG_CONFIG_HOME".to_string(),
                    "/nonexistent-canon-clerk-xdg-dir".to_string(),
                ),
            ]);
            run_apprise_with_snapshot_and_provider(
                &base_args,
                &mut Cursor::new(b""),
                &mut Vec::new(),
                &ws,
                &unpinned_google_env,
                &probe,
            )
            .expect("default gemini-decision-1 apprise on 60 canons");
            assert_eq!(
                *probe.dec_batch_sizes.lock().expect("lock"),
                vec![5, 60, 180],
                "default google:gemini-decision-1 must run 5-noul screen, 60-noul Pass-1 apprise, and 180-noul Pass-2 salience in single 256-noul passes"
            );

            // 3. Explicit typesafe:jev-latest preserves its 48-noul batch profile (Pass 1: 48+12; Pass 2: 3*16=48 x3 + 3*12=36)
            probe.dec_batch_sizes.lock().expect("lock").clear();
            let mut jev_env = unpinned_google_env;
            jev_env.insert(ENV_TYPESAFE_API_KEY.to_string(), "test-jev-key".to_string());
            let jev_args = AppriseArgs {
                models: AppriseNodeModelArgs {
                    apprise_model: Some(
                        crate::caseload::DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL.to_string(),
                    ),
                    ..AppriseNodeModelArgs::default()
                },
                ..base_args
            };
            run_apprise_with_snapshot_and_provider(
                &jev_args,
                &mut Cursor::new(b""),
                &mut Vec::new(),
                &ws,
                &jev_env,
                &probe,
            )
            .expect("jev-latest apprise on 60 canons");
            probe.dec_batch_sizes.lock().expect("lock").sort_unstable();
            assert_eq!(
                *probe.dec_batch_sizes.lock().expect("lock"),
                vec![5, 12, 36, 48, 48, 48, 48],
                "discriminative Jev must preserve its 48-noul batch ceiling across Pass 1 and Pass 2 (after 5-noul screen)"
            );
        }
    }

    mod github_issue_ingestion {
        use super::*;
        use crate::caseload::DiscoveryMode;
        use crate::github::{ENV_GH_TOKEN, ENV_GITHUB_API_URL};
        use std::net::TcpListener;
        use std::sync::Arc;
        use std::thread;

        #[test]
        fn test_apprise_numbered_github_issue_defaults_all_canons_via_loopback_mock() {
            let issue_json = r###"{
                "number": 397,
                "title": "Ingest GitHub Issues via --github-issue",
                "body": "## Plan\nWire `--github-issue` into intake and apprise.",
                "labels": [{"name": "scope: cli"}],
                "user": {"login": "jimbojw"},
                "html_url": "https://github.com/PAIR-code/canon-clerk/issues/397"
            }"###;

            let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
            let addr = listener.local_addr().expect("local addr");
            let captured = Arc::new(Mutex::new(Vec::<String>::new()));
            let captured_server = Arc::clone(&captured);

            let server = thread::spawn(move || {
                let (mut stream, _) = listener.accept().expect("accept");
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).expect("read request");
                captured_server
                    .lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&buf[..n]).to_string());
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{issue_json}",
                    issue_json.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            });

            let cli = Cli::try_parse_from([
                "canon-clerk",
                "apprise",
                "--github-issue",
                "397",
                "--github-repo",
                "PAIR-code/canon-clerk",
                "--no-standard-canons",
                "--json",
            ])
            .expect("parse apprise --github-issue 397");
            let Some(Commands::Apprise(args)) = cli.command else {
                panic!("expected apprise command");
            };

            let mut env = test_env_with_key();
            env.insert(ENV_GH_TOKEN.to_string(), "ghp_test_token".to_string());
            env.insert(ENV_GITHUB_API_URL.to_string(), format!("http://{addr}"));

            let snapshot = valid_snapshot();
            let provider = StubProvider::succeeding(json!({
                "assessments": [{
                    "canon_path": ".canons/cli/cli-flags-must-use-positive-polarity.md",
                    "apprisal_score": 0.90
                }]
            }));
            let mut stdout = Vec::new();
            let caseload = run_apprise_with_snapshot_and_provider(
                &args,
                &mut Cursor::new(Vec::<u8>::new()),
                &mut stdout,
                &snapshot,
                &env,
                &provider,
            )
            .expect("apprise --github-issue 397 succeeds");

            server.join().expect("server thread");

            let reqs = captured.lock().unwrap();
            assert!(
                reqs[0].starts_with("GET /repos/PAIR-code/canon-clerk/issues/397 HTTP/1.1"),
                "unexpected request: {}",
                reqs[0]
            );
            assert!(
                reqs[0]
                    .to_ascii_lowercase()
                    .contains("authorization: bearer ghp_test_token")
            );

            let intake = caseload.intake.as_ref().expect("intake present");
            assert!(
                intake
                    .intent
                    .as_deref()
                    .unwrap()
                    .contains("#397: Ingest GitHub Issues via --github-issue")
            );
            assert!(intake.linked_issues.is_none());
            assert_eq!(
                caseload.discovery.as_ref().unwrap().mode,
                DiscoveryMode::AllCanons
            );
            assert!(
                caseload
                    .apprisal
                    .as_ref()
                    .unwrap()
                    .assessments
                    .contains_key(".canons/cli/cli-flags-must-use-positive-polarity.md")
            );
        }
    }

    mod screen_gating {
        use super::*;
        use crate::caseload::{
            CaseloadScreening, CaseloadSurvey, CaseloadValidation, ScreeningOutcome,
            ScreeningScores,
        };

        fn upstream_with_screening(scr: CaseloadScreening) -> Vec<u8> {
            let caseload = Caseload::new()
                .with_intake(CaseloadIntake {
                    intent: Some("Incoming issue text".to_string()),
                    target_paths: vec!["src/auth/login.rs".to_string()],
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery {
                    candidate_canons: vec![
                        ".canons/auth/auth-caches-must-define-ttl-window.md".to_string(),
                    ],
                    ..CaseloadDiscovery::default()
                })
                .with_validation(CaseloadValidation::default())
                .with_survey(CaseloadSurvey::default())
                .with_config(CaseloadConfig::default())
                .with_screening(scr);
            serde_json::to_vec(&caseload).expect("serialize upstream caseload")
        }

        #[test]
        fn test_apprise_halts_exit_1_on_adversarial_and_omits_apprisal() {
            let scr = CaseloadScreening::from_scores(
                ScreeningScores {
                    good_faith: 0.05,
                    in_scope: Some(0.85),
                    actionable: 0.90,
                    bug_report: 0.10,
                    change_proposal: 0.20,
                    question: 0.05,
                },
                true,
                0.5,
            );
            assert_eq!(scr.outcome, ScreeningOutcome::Adversarial);

            let provider = StubProvider::succeeding(json!({ "assessments": [] }));
            let args = AppriseArgs {
                io: CaseloadIoArgs {
                    caseload: Some("-".to_string()),
                    json: true,
                    ..CaseloadIoArgs::default()
                },
                ..AppriseArgs::default()
            };
            let mut stdout = Vec::new();
            let err = run_apprise_with_snapshot_and_provider(
                &args,
                &mut Cursor::new(upstream_with_screening(scr)),
                &mut stdout,
                &valid_snapshot(),
                &test_env_with_key(),
                &provider,
            )
            .expect_err("adversarial inquiry must halt apprise with exit 1");
            assert_eq!(err.exit_code(), 1);
            assert_eq!(provider.call_count(), 0);
            let decoded: Caseload =
                serde_json::from_slice(&stdout).expect("valid caseload json on adversarial halt");
            assert!(decoded.screening.is_some());
            assert!(decoded.apprisal.is_none());
        }

        #[test]
        fn test_apprise_short_circuits_exit_0_on_non_actionable_and_out_of_scope() {
            let snapshot = valid_snapshot();
            let env = test_env_with_key();
            for (outcome, scores) in [
                (
                    ScreeningOutcome::NonActionable,
                    ScreeningScores {
                        good_faith: 0.95,
                        in_scope: Some(0.92),
                        actionable: 0.12,
                        bug_report: 0.05,
                        change_proposal: 0.08,
                        question: 0.94,
                    },
                ),
                (
                    ScreeningOutcome::OutOfScope,
                    ScreeningScores {
                        good_faith: 0.96,
                        in_scope: Some(0.09),
                        actionable: 0.85,
                        bug_report: 0.10,
                        change_proposal: 0.80,
                        question: 0.05,
                    },
                ),
            ] {
                let scr = CaseloadScreening::from_scores(scores, true, 0.5);
                assert_eq!(scr.outcome, outcome);
                let provider = StubProvider::succeeding(json!({ "assessments": [] }));
                let args = AppriseArgs {
                    io: CaseloadIoArgs {
                        caseload: Some("-".to_string()),
                        ..CaseloadIoArgs::default()
                    },
                    ..AppriseArgs::default()
                };
                let mut stdout = Vec::new();
                let caseload = run_apprise_with_snapshot_and_provider(
                    &args,
                    &mut Cursor::new(upstream_with_screening(scr)),
                    &mut stdout,
                    &snapshot,
                    &env,
                    &provider,
                )
                .expect("non-eligible inquiry must short-circuit exit 0");
                assert_eq!(provider.call_count(), 0);
                assert!(caseload.apprisal.is_none());
                let rendered = String::from_utf8(stdout).expect("utf8");
                assert!(
                    rendered.contains(&format!(
                        "⊘ apprise   : (fast-forward: {})",
                        outcome.as_str()
                    )),
                    "expected fast-forward watermark for {outcome}, got:\n{rendered}"
                );
            }
        }
    }
}
