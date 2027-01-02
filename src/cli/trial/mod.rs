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

//! CLI driving adapter for the `canon-clerk trial` subcommand (`docs/architecture/nodes/trial.md` §5).

mod args;
pub mod guards;
mod render;

pub use args::{TrialArgs, TrialFormat};

use crate::caseload::{Caseload, CaseloadTrial, TrialThresholdBand};
use crate::cli::CliError;
use crate::cli::admit::guards::resolve_admit_threshold;
use crate::cli::docket::guards::resolve_docket_threshold;
use crate::cli::io::{ensure_stage_stdin, write_caseload_file};
use crate::cli::node_args::UnqualifiedTuningHints;
use crate::cli::provenance::StageDisposition;
use crate::cli::scheduler::adjudication::{
    AdjudicationOutcome, AdjudicationPlan, AdjudicationTarget, AdmitStageConfig,
    DismissStageConfig, DocketStageConfig, TrialStageConfig, VetStageConfig,
    run_adjudication_cascade,
};
use crate::cli::scheduler::feeders::{
    CascadeDiscoverRequest, resolve_cascade_discover, resolve_cascade_intake,
    resolve_closure_validate,
};
use crate::cli::scheduler::{
    ClosureBackend, LiveCliContext, SchedulerContext, materialize_closure_snapshot,
};
use crate::cli::vet::guards::resolve_vet_threshold;
use crate::discover::WorkspaceSnapshot;
use crate::provider::StructuredModelProvider;
use crate::telemetry::TelemetrySession;
use guards::{
    TrialThresholdOverrides, can_fast_forward_completed_trial, resolve_trial_threshold_band,
};
use render::{TrialWatermarks, render_trial_output};
use std::collections::BTreeMap;
use std::io::{Read, Write};

/// Executes `canon-clerk trial` against live workspace files and provider endpoints.
///
/// # Errors
///
/// Returns [`CliError`] with exit code `2` on usage, configuration, or provider errors,
/// and exit code `1` on local workspace I/O errors.
pub fn run_trial_live_with_telemetry(
    args: &TrialArgs,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    telemetry: &TelemetrySession<'_>,
) -> Result<i32, CliError> {
    let live = LiveCliContext::from_process()?;
    let backend = live.live_backend();
    let ctx = live.scheduler_context(&backend, telemetry);
    run_trial_closure(args, &ctx, stdin, stdout)
}

/// Executes `canon-clerk trial` hermetically against an in-memory [`WorkspaceSnapshot`]
/// and mock [`StructuredModelProvider`].
///
/// # Errors
///
/// Returns [`CliError`] with exit code `2` on usage, configuration, or provider errors,
/// or exit code `1` on stream or `--out` file I/O errors.
#[allow(
    clippy::too_many_arguments,
    reason = "Hermetic CLI test harness injecting snapshot, provider, environment, and I/O streams"
)]
pub fn run_trial_with_snapshot_and_provider(
    args: &TrialArgs,
    workspace: &WorkspaceSnapshot,
    provider: &dyn StructuredModelProvider,
    env: &BTreeMap<String, String>,
    verbose: bool,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    telemetry: &TelemetrySession<'_>,
) -> Result<i32, CliError> {
    let backend = ClosureBackend::Hermetic {
        workspace,
        provider,
    };
    let ctx = SchedulerContext {
        env,
        stored_config: None,
        backend: &backend,
        telemetry,
    };
    let mut effective_args = args.clone();
    effective_args.verbose |= verbose;
    run_trial_closure(&effective_args, &ctx, stdin, stdout)
}

#[derive(Clone, Copy)]
struct ResolvedTrialThresholds {
    docket: f64,
    admit: f64,
    vet: f64,
    trial: TrialThresholdBand,
}

fn run_trial_closure(
    args: &TrialArgs,
    ctx: &SchedulerContext<'_>,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
) -> Result<i32, CliError> {
    args.rejected_github_issue.validate_contentious("trial")?;
    args.rejected_unqualified.validate(&UnqualifiedTuningHints {
        subcommand: "trial",
        threshold_hint: "`--trial-clear-threshold`, `--trial-fail-threshold`, `--vet-threshold`, `--admit-threshold`, or `--docket-threshold`",
        model_hint: "`--trial-model`, `--vet-model`, `--dismiss-model`, `--admit-model`, or `--docket-model`",
        batch_hint: Some("`--docket-batch-size <COUNT>`"),
        concurrency_hint: "`--trial-concurrency`, `--vet-concurrency`, `--dismiss-concurrency`, `--admit-concurrency`, or `--docket-concurrency`",
    })?;
    let node_models = args.models.resolve_node_models()?;
    args.provider.validate_thinking_flags()?;
    ensure_stage_stdin(&args.filing, &args.canons, &args.caseload)?;

    let stored = ctx.stored_config.as_ref();
    let verbose = crate::cli::telemetry::resolve_verbose_flag(args.verbose, ctx.env)?;
    let thresholds = ResolvedTrialThresholds {
        trial: resolve_trial_threshold_band(
            TrialThresholdOverrides {
                clear: args.trial_clear_threshold,
                fail: args.trial_fail_threshold,
            },
            ctx.env,
            stored,
        )?,
        vet: resolve_vet_threshold(args.vet_threshold, ctx.env, stored)?,
        admit: resolve_admit_threshold(args.admit_threshold, ctx.env, stored)?,
        docket: resolve_docket_threshold(args.docket_threshold, ctx.env, stored)?,
    };

    let incoming = args.caseload.read_caseload(stdin)?;
    let intake_opts = args
        .filing
        .resolve_intake_options_with_env(stdin, ctx.env)?
        .intake;

    let has_overrides = args.trial_clear_threshold.is_some()
        || args.trial_fail_threshold.is_some()
        || args.trial_concurrency.is_some()
        || args.models.trial_model.is_some()
        || args.provider.provider.is_some();

    if let Some(completed) = incoming.as_ref()
        && can_fast_forward_completed_trial(completed, has_overrides)
        && !crate::cli::docket::guards::has_concrete_cli_filing(&intake_opts)
    {
        let watermarks = uniform_trial_watermarks(StageDisposition::PrePopulated, None, thresholds);
        return finish_trial_response(completed, watermarks, args, ctx, verbose, stdout)
            .map(|()| trial_exit_code(completed.trial.as_ref()));
    }

    let has_filing = crate::cli::docket::guards::has_concrete_cli_filing(&intake_opts)
        || incoming.as_ref().is_some_and(|c| c.intake.is_some());
    if !has_filing {
        return Err(CliError::usage(
            "No filing source provided for `trial`.\n  \
             Hint: Pipe a diff via standard input ('--diff -'), specify target paths ('src/...', '-', '--all-targets'), \
             or pass an upstream caseload ('--caseload <PATH|->') with '.intake' populated.",
        ));
    }

    execute_trial_after_filing(
        args,
        ctx,
        stdin,
        stdout,
        incoming,
        &intake_opts,
        node_models,
        thresholds,
        verbose,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal continuation after input validation and fast-forward checks"
)]
fn execute_trial_after_filing(
    args: &TrialArgs,
    ctx: &SchedulerContext<'_>,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    incoming: Option<Caseload>,
    intake_opts: &crate::intake::IntakeOptions,
    node_models: std::collections::BTreeMap<crate::caseload::HeuristicNode, String>,
    thresholds: ResolvedTrialThresholds,
    verbose: bool,
) -> Result<i32, CliError> {
    let intake_res = resolve_cascade_intake("trial", intake_opts, incoming, ctx.telemetry)?;
    let intake_disp = intake_res.disposition;
    let (mut snapshot, inline_canons) =
        materialize_closure_snapshot(ctx.backend, &args.canons, stdin, &intake_res.caseload)?;
    let total_workspace_canons = Some(snapshot.canons.len());
    let (after_discover, discover_disp) = resolve_cascade_discover(
        &CascadeDiscoverRequest {
            canons: &args.canons,
            inline_canons: &inline_canons,
            snapshot: &snapshot,
            intake_changed: intake_res.intake_changed,
        },
        intake_res.caseload,
        ctx.telemetry,
    )?;

    if after_discover
        .effective_candidate_canons()
        .is_some_and(<[String]>::is_empty)
    {
        let out =
            after_discover.with_trial(CaseloadTrial::default().with_thresholds(thresholds.trial));
        let mut watermarks = uniform_trial_watermarks(
            StageDisposition::SkippedZeroCandidates,
            total_workspace_canons,
            thresholds,
        );
        watermarks.intake = intake_disp;
        watermarks.discover = StageDisposition::ZeroCandidateShortCircuit;
        finish_trial_response(&out, watermarks, args, ctx, verbose, stdout)?;
        return Ok(0);
    }

    let (after_validate, validate_disp) =
        resolve_closure_validate(after_discover, &snapshot, ctx.telemetry)?;
    if after_validate
        .validation
        .as_ref()
        .is_some_and(|v| v.has_errors)
    {
        let mut watermarks = uniform_trial_watermarks(
            StageDisposition::SkippedValidationFailed,
            total_workspace_canons,
            thresholds,
        );
        watermarks.intake = intake_disp;
        watermarks.discover = discover_disp;
        watermarks.validate = StageDisposition::ValidationFailed;
        finish_trial_response(&after_validate, watermarks, args, ctx, verbose, stdout)?;
        return Ok(1);
    }

    let plan = build_trial_plan(args, node_models, thresholds);
    let outcome = run_adjudication_cascade(&plan, after_validate, &mut snapshot, ctx)?;
    let AdjudicationOutcome::Completed {
        caseload: final_caseload,
        dispositions,
    } = outcome
    else {
        ctx.telemetry.finish_pipeline();
        return Err(CliError::runtime(
            "Unexpected credential-skip outcome during `trial` execution.",
        ));
    };

    let watermarks = TrialWatermarks {
        intake: intake_disp,
        discover: discover_disp,
        validate: validate_disp,
        configure: dispositions.configure,
        docket: dispositions.docket,
        admit: dispositions.admit,
        dismiss: dispositions.dismiss,
        vet: dispositions.vet,
        trial: dispositions.trial,
        total_workspace_canons,
        docket_threshold: thresholds.docket,
        admit_threshold: thresholds.admit,
        vet_threshold: thresholds.vet,
        trial_thresholds: thresholds.trial,
    };
    finish_trial_response(&final_caseload, watermarks, args, ctx, verbose, stdout)?;
    Ok(trial_exit_code(final_caseload.trial.as_ref()))
}

const fn uniform_trial_watermarks(
    disp: StageDisposition,
    total_workspace_canons: Option<usize>,
    thresholds: ResolvedTrialThresholds,
) -> TrialWatermarks {
    TrialWatermarks {
        intake: disp,
        discover: disp,
        validate: disp,
        configure: disp,
        docket: disp,
        admit: disp,
        dismiss: disp,
        vet: disp,
        trial: disp,
        total_workspace_canons,
        docket_threshold: thresholds.docket,
        admit_threshold: thresholds.admit,
        vet_threshold: thresholds.vet,
        trial_thresholds: thresholds.trial,
    }
}

fn finish_trial_response(
    caseload: &Caseload,
    watermarks: TrialWatermarks,
    args: &TrialArgs,
    ctx: &SchedulerContext<'_>,
    verbose: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    ctx.telemetry.finish_pipeline();
    if let Some(path) = &args.caseload.output_caseload {
        write_caseload_file(path, caseload)?;
    }
    render_trial_output(
        caseload,
        watermarks,
        args.effective_format(),
        args.sort,
        verbose,
        stdout,
    )
}

fn build_trial_plan(
    args: &TrialArgs,
    node_models: BTreeMap<crate::caseload::HeuristicNode, String>,
    thresholds: ResolvedTrialThresholds,
) -> AdjudicationPlan<'_> {
    AdjudicationPlan {
        target: AdjudicationTarget::Trial,
        provider: &args.provider,
        node_models,
        transport: &args.transport,
        diff_context: Some(&args.diff_context),
        classify: &args.classify,
        docket: DocketStageConfig {
            threshold: thresholds.docket,
            batch_size: args.docket_batch_size,
            concurrency: args.docket_concurrency,
            has_cli_overrides: args.docket_threshold.is_some()
                || args.docket_batch_size.is_some()
                || args.docket_concurrency.is_some()
                || args.models.docket_model.is_some(),
        },
        admit: Some(AdmitStageConfig {
            threshold: thresholds.admit,
            concurrency: args.admit_concurrency,
            has_cli_overrides: args.admit_threshold.is_some()
                || args.admit_concurrency.is_some()
                || args.models.admit_model.is_some(),
        }),
        dismiss: Some(DismissStageConfig {
            concurrency: args.dismiss_concurrency,
            has_model_override: args.models.dismiss_model.is_some(),
        }),
        vet: Some(VetStageConfig {
            threshold: thresholds.vet,
            concurrency: args.vet_concurrency,
            has_cli_overrides: args.vet_threshold.is_some()
                || args.vet_concurrency.is_some()
                || args.models.vet_model.is_some(),
        }),
        trial: Some(TrialStageConfig {
            thresholds: thresholds.trial,
            concurrency: args.trial_concurrency,
            has_cli_overrides: args.trial_clear_threshold.is_some()
                || args.trial_fail_threshold.is_some()
                || args.trial_concurrency.is_some()
                || args.models.trial_model.is_some(),
        }),
        audit: None,
    }
}

fn trial_exit_code(trial: Option<&CaseloadTrial>) -> i32 {
    let Some(t) = trial else {
        return 0;
    };
    if t.failed_cases.is_empty() && t.escalated_cases.is_empty() {
        0
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caseload::{
        CanonTrialAssessment, Caseload, CaseloadTrial, DEFAULT_TRIAL_CLEAR_THRESHOLD,
        DEFAULT_TRIAL_FAIL_THRESHOLD, TrialAnchor, TrialDisposition, TrialOrigin,
    };
    use crate::provider::{
        DecisionRequest, DecisionResponse, GenerationRequest, GenerationResponse, ProviderError,
    };
    use std::io::Cursor;

    struct NoopProvider;
    impl StructuredModelProvider for NoopProvider {
        fn generate_structured(
            &self,
            _request: &GenerationRequest,
        ) -> Result<GenerationResponse, ProviderError> {
            unreachable!("trial never calls generative provider")
        }
        fn evaluate_decisions(
            &self,
            _request: &DecisionRequest,
        ) -> Result<DecisionResponse, ProviderError> {
            unreachable!("fast-forward test should not call decision provider")
        }
    }

    mod exit_codes_and_output_modes {
        use super::*;

        #[test]
        fn test_trial_cli_exit_codes_and_output_modes_over_injectable_streams() {
            let mut cases = BTreeMap::new();
            cases.insert(
                "standard:a/ok".to_string(),
                CanonTrialAssessment {
                    trial_summary: "Cleared.".to_string(),
                    disposition: TrialDisposition::Cleared,
                    origin: TrialOrigin::VetContested,
                    escalation_reason: None,
                    compliant_score: Some(0.95),
                    violates_score: Some(0.04),
                    anchors: Vec::new(),
                },
            );
            let cleared_cl = Caseload::new()
                .with_intake(crate::caseload::CaseloadIntake::default())
                .with_trial(CaseloadTrial::from_cases(cases));
            let json_in = serde_json::to_string(&cleared_cl).expect("serialize");

            let mut args = TrialArgs::default();
            args.caseload.caseload = Some("-".to_string());
            args.format = TrialFormat::Compact;

            let mut stdin = Cursor::new(json_in.as_bytes());
            let mut stdout = Vec::new();
            let code = run_trial_with_snapshot_and_provider(
                &args,
                &WorkspaceSnapshot::default(),
                &NoopProvider,
                &BTreeMap::new(),
                false,
                &mut stdin,
                &mut stdout,
                &TelemetrySession::noop(),
            )
            .expect("trial compact cleared");
            assert_eq!(code, 0);
            assert!(stdout.is_empty(), "compact mode omits cleared cases");

            // Now test a failed case returning exit code 1 and emitting localized anchor.
            let mut fail_cases = BTreeMap::new();
            fail_cases.insert(
                "standard:b/viol".to_string(),
                CanonTrialAssessment {
                    trial_summary: "Confirmed violation.".to_string(),
                    disposition: TrialDisposition::Failed,
                    origin: TrialOrigin::VetContested,
                    escalation_reason: None,
                    compliant_score: Some(0.05),
                    violates_score: Some(0.94),
                    anchors: vec![TrialAnchor {
                        path: "src/lib.rs".to_string(),
                        start_line: 12,
                        end_line: 15,
                        violation_score: 0.94,
                    }],
                },
            );
            let failed_cl = Caseload::new()
                .with_intake(crate::caseload::CaseloadIntake::default())
                .with_trial(CaseloadTrial::from_cases(fail_cases));
            let fail_json = serde_json::to_string(&failed_cl).expect("serialize");

            let mut stdin2 = Cursor::new(fail_json.as_bytes());
            let mut stdout2 = Vec::new();
            let code2 = run_trial_with_snapshot_and_provider(
                &args,
                &WorkspaceSnapshot::default(),
                &NoopProvider,
                &BTreeMap::new(),
                false,
                &mut stdin2,
                &mut stdout2,
                &TelemetrySession::noop(),
            )
            .expect("trial compact failed");
            assert_eq!(code2, 1);
            let out_str = String::from_utf8(stdout2).expect("utf8");
            assert!(out_str.contains("standard:b/viol\tfailed\t0.94\t0.05\tsrc/lib.rs:L12..L15"));
        }

        #[test]
        fn test_trial_cli_rejects_naked_invocation_with_exit_2() {
            let args = TrialArgs::default();
            let mut stdin = Cursor::new(Vec::<u8>::new());
            let mut stdout = Vec::new();
            let err = run_trial_with_snapshot_and_provider(
                &args,
                &WorkspaceSnapshot::default(),
                &NoopProvider,
                &BTreeMap::new(),
                false,
                &mut stdin,
                &mut stdout,
                &TelemetrySession::noop(),
            )
            .expect_err("naked invocation must fail with usage error");
            assert_eq!(err.exit_code(), 2);
            assert_eq!(DEFAULT_TRIAL_CLEAR_THRESHOLD, 0.80);
            assert_eq!(DEFAULT_TRIAL_FAIL_THRESHOLD, 0.80);
        }
    }
}
