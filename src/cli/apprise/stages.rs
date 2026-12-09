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

//! Guarded Branch A and JIT Branch B execution steps for `canon-clerk apprise`.

use super::AppriseArgs;
use super::guards::{resolve_apprise_batch_size, resolve_apprise_concurrency};
use super::render::AppriseThresholds;
use crate::apprise::{AppriseOptions, execute_apprise};
use crate::caseload::{
    Caseload, CaseloadSurvey, ClassificationOutcome, HeuristicNode, IntakeScope,
};
use crate::classify::{ClassifyOptions, execute_classify};
use crate::cli::CliError;
use crate::cli::args::CanonSelectionArgs;
use crate::cli::classify::{classify_disposition_for_outcome, map_classify_error};
use crate::cli::closure::{ClosureBackend, has_provider_overrides, merge_metadata_onto_intake};
use crate::cli::provenance::StageDisposition;
use crate::cli::runners::{
    build_live_model_provider, map_discover_error, resolve_closure_branch_b_options,
    run_branch_b_configure,
};
use crate::cli::survey::map_survey_error;
use crate::configure::{ConfigureScope, StoredConfig, can_fast_forward_existing_config};
use crate::discover::{DiscoverOptions, WorkspaceSnapshot, execute_discover_with_root};
use crate::intake::{IntakeError, IntakeOptions, execute_intake};
use crate::survey::execute_survey_on_disk;
use crate::telemetry::{PipelineStage, TelemetrySession};
use std::collections::BTreeMap;

/// Terminal outcome of the JIT `[survey, configure, classify, apprise]` tail of `canon-clerk apprise`.
pub(super) enum AppriseJitOutcome {
    Completed {
        caseload: Caseload,
        survey_disp: StageDisposition,
        configure_disp: StageDisposition,
        classify_disp: StageDisposition,
    },
    ShortCircuitedNonEligible {
        caseload: Caseload,
        survey_disp: StageDisposition,
        configure_disp: StageDisposition,
        classify_disp: StageDisposition,
    },
    HaltedAdversarial {
        caseload: Caseload,
        survey_disp: StageDisposition,
        configure_disp: StageDisposition,
        classify_disp: StageDisposition,
    },
}

pub(super) fn resolve_apprise_intake(
    intake_opts: &IntakeOptions,
    incoming: Option<Caseload>,
    telemetry: &TelemetrySession<'_>,
) -> Result<(Caseload, StageDisposition, bool), CliError> {
    if !intake_opts.has_designated_source() {
        let existing = incoming.ok_or_else(|| {
            CliError::usage("Missing upstream caseload or filing inputs for `apprise`.")
        })?;
        return Ok((existing, StageDisposition::PrePopulated, false));
    }

    telemetry.run_stage(PipelineStage::Intake, |_scope| {
        execute_apprise_intake_body(intake_opts, incoming)
    })
}

fn execute_apprise_intake_body(
    intake_opts: &IntakeOptions,
    mut incoming: Option<Caseload>,
) -> Result<(Caseload, StageDisposition, bool), CliError> {
    let cli_has_targets = intake_opts.all_targets
        || intake_opts.patch_content.is_some()
        || intake_opts.target_paths.is_some();

    if !cli_has_targets
        && let Some(existing) = incoming.as_mut()
        && let Some(prev_intake) = existing.intake.take()
    {
        let intent_overridden = intake_opts
            .intent
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let merged = merge_metadata_onto_intake(prev_intake, intake_opts);
        if intent_overridden {
            existing.classification = None;
        }
        existing.apprisal = None;
        existing.intake = Some(merged);
        return Ok((existing.clone(), StageDisposition::Executed, false));
    }

    let mut effective_opts = intake_opts.clone();
    if effective_opts.intent.is_none() {
        effective_opts.intent = incoming
            .as_ref()
            .and_then(|c| c.intake.as_ref())
            .and_then(|i| i.intent.clone());
    }

    let mut updated = execute_intake(&effective_opts, incoming).map_err(|err| match err {
        IntakeError::MissingInputSource | IntakeError::MalformedDiff(_) => {
            CliError::usage(err.to_string())
        }
    })?;
    if cli_has_targets {
        updated.discovery = None;
        updated.validation = None;
        updated.apprisal = None;
    }
    Ok((updated, StageDisposition::Executed, cli_has_targets))
}

pub(super) fn resolve_apprise_discover(
    canons: &CanonSelectionArgs,
    inline_canons: &BTreeMap<String, String>,
    mut caseload: Caseload,
    snapshot: &WorkspaceSnapshot,
    workspace_root: Option<&std::path::Path>,
    target_changed: bool,
    telemetry: &TelemetrySession<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if caseload.discovery.is_some() && !target_changed && canons.is_empty() {
        return Ok((caseload, StageDisposition::PrePopulated));
    }

    caseload.discovery = None;
    caseload.validation = None;
    caseload.apprisal = None;

    let intake_has_targets = caseload.intake.as_ref().is_some_and(|i| {
        i.scope == IntakeScope::AllTargets || !i.target_paths.is_empty() || !i.diffs.is_empty()
    });
    let discover_opts = DiscoverOptions {
        all_canons: canons.all_canons || !intake_has_targets,
        canon_patterns: canons.canon.clone(),
        include_builtins: canons.include_builtins(),
        include_workspace_canons: canons.include_workspace_canons(),
        inline_canons: inline_canons.clone(),
    };

    let updated = telemetry.run_stage(PipelineStage::Discover, |_scope| {
        execute_discover_with_root(&discover_opts, caseload, snapshot, workspace_root)
            .map_err(map_discover_error)
    })?;
    Ok((updated, StageDisposition::Executed))
}

fn resolve_apprise_survey(
    args: &AppriseArgs,
    env: &BTreeMap<String, String>,
    mut caseload: Caseload,
    backend: &ClosureBackend<'_>,
    telemetry: &TelemetrySession<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    let survey_opts = args.survey.resolve_options(env)?;
    if caseload.survey.is_some() && !args.survey.has_explicit_overrides() {
        return Ok((caseload, StageDisposition::PrePopulated));
    }
    caseload.classification = None;
    let surveyed = telemetry.run_stage(PipelineStage::Survey, |_scope| match backend {
        ClosureBackend::LiveDisk { workspace_root } => {
            execute_survey_on_disk(&survey_opts, Some(caseload), workspace_root)
                .map_err(map_survey_error)
        }
        ClosureBackend::Hermetic { .. } => Ok(caseload.with_survey(CaseloadSurvey::default())),
    })?;
    Ok((surveyed, StageDisposition::Executed))
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal stage helper threading CLI args, env, stored config, threshold, caseload, provider, backend, and telemetry"
)]
fn resolve_apprise_classify(
    args: &AppriseArgs,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
    classify_threshold: f64,
    configured: Caseload,
    live_provider: Option<&crate::provider::MultiModelProvider>,
    backend: &ClosureBackend<'_>,
    telemetry: &TelemetrySession<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if configured.classification.is_some() {
        return Ok((configured, StageDisposition::PrePopulated));
    }
    let classify_model = configured
        .config
        .as_ref()
        .and_then(|c| c.model_for(HeuristicNode::Classify))
        .unwrap_or_default()
        .to_string();
    let classify_timeout_ms =
        args.transport
            .resolve_timeout_ms_for_model(env, stored, &classify_model)?;
    let classify_opts = ClassifyOptions {
        threshold: classify_threshold,
        timeout: std::time::Duration::from_millis(classify_timeout_ms),
    };
    let out = telemetry
        .run_stage(PipelineStage::Classify, |scope| match backend {
            ClosureBackend::Hermetic { provider, .. } => {
                let instrumented = scope.instrument_provider(*provider);
                execute_classify(&classify_opts, configured, &instrumented)
            }
            ClosureBackend::LiveDisk { .. } => {
                let active = live_provider.ok_or(crate::classify::ClassifyError::MissingConfig)?;
                let instrumented = scope.instrument_provider(active);
                execute_classify(&classify_opts, configured, &instrumented)
            }
        })
        .map_err(map_classify_error)?;
    let disp = out
        .classification
        .as_ref()
        .map_or(StageDisposition::Executed, |c| {
            classify_disposition_for_outcome(c.outcome)
        });
    Ok((out, disp))
}

/// Named-field batching and concurrency tuning parameters for `apprise`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AppriseExecutionTuning {
    max_canons_per_call: Option<usize>,
    max_concurrent_calls: Option<usize>,
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal stage helper threading CLI args, env, stored config, thresholds, caseload, workspace, backend, and telemetry"
)]
pub(super) fn execute_jit_survey_configure_classify_and_apprise(
    args: &AppriseArgs,
    env: &BTreeMap<String, String>,
    stored_config: Option<StoredConfig>,
    thresholds: AppriseThresholds,
    caseload: Caseload,
    snapshot: &WorkspaceSnapshot,
    backend: &ClosureBackend<'_>,
    telemetry: &TelemetrySession<'_>,
) -> Result<AppriseJitOutcome, CliError> {
    let (mut caseload, survey_disp) =
        resolve_apprise_survey(args, env, caseload, backend, telemetry)?;

    let configure_options = resolve_closure_branch_b_options(
        &args.provider,
        args.models.resolve_node_models()?,
        ConfigureScope::closure([HeuristicNode::Classify, HeuristicNode::Apprise]),
        stored_config,
        env,
    )?;
    let tuning = AppriseExecutionTuning {
        max_canons_per_call: resolve_apprise_batch_size(
            args.apprise_batch_size,
            env,
            configure_options.stored_config.as_ref(),
        )?,
        max_concurrent_calls: resolve_apprise_concurrency(
            args.apprise_concurrency,
            env,
            configure_options.stored_config.as_ref(),
        )?,
    };
    let retry_policy = args
        .transport
        .resolve_retry_policy(env, configure_options.stored_config.as_ref())?;
    let config_was_present =
        can_fast_forward_existing_config(&configure_options, caseload.config.as_ref());
    caseload.apprisal = None;
    if args.classify_threshold.is_some()
        || args.models.classify_model.is_some()
        || has_provider_overrides(&args.provider)
    {
        caseload.classification = None;
    }

    let configured = run_branch_b_configure(&configure_options, Some(caseload), telemetry)?;
    let configure_disp = if config_was_present {
        StageDisposition::PrePopulated
    } else {
        StageDisposition::Executed
    };
    let cfg_snapshot = configured.config.clone().unwrap_or_default();
    let live_provider = match backend {
        ClosureBackend::Hermetic { .. } => None,
        ClosureBackend::LiveDisk { .. } => Some(build_live_model_provider(
            &configure_options,
            &cfg_snapshot,
            retry_policy,
        )?),
    };

    let (classified, classify_disp) = resolve_apprise_classify(
        args,
        env,
        configure_options.stored_config.as_ref(),
        thresholds.classify,
        configured,
        live_provider.as_ref(),
        backend,
        telemetry,
    )?;

    if let Some(cls) = classified.classification.as_ref() {
        match cls.outcome {
            ClassificationOutcome::Adversarial => {
                return Ok(AppriseJitOutcome::HaltedAdversarial {
                    caseload: classified,
                    survey_disp,
                    configure_disp,
                    classify_disp,
                });
            }
            ClassificationOutcome::OutOfScope | ClassificationOutcome::NonActionable => {
                return Ok(AppriseJitOutcome::ShortCircuitedNonEligible {
                    caseload: classified,
                    survey_disp,
                    configure_disp,
                    classify_disp,
                });
            }
            ClassificationOutcome::Eligible => {}
        }
    }

    let enriched = run_apprise_stage(
        args,
        env,
        configure_options.stored_config.as_ref(),
        &cfg_snapshot,
        thresholds.apprise,
        tuning,
        classified,
        snapshot,
        live_provider.as_ref(),
        backend,
        telemetry,
    )?;

    Ok(AppriseJitOutcome::Completed {
        caseload: enriched,
        survey_disp,
        configure_disp,
        classify_disp,
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal stage helper threading CLI args, env, config, tuning, caseload, snapshot, provider, backend, and telemetry"
)]
fn run_apprise_stage(
    args: &AppriseArgs,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
    cfg_snapshot: &crate::caseload::CaseloadConfig,
    threshold: f64,
    tuning: AppriseExecutionTuning,
    classified: Caseload,
    snapshot: &WorkspaceSnapshot,
    live_provider: Option<&crate::provider::MultiModelProvider>,
    backend: &ClosureBackend<'_>,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    let apprise_model = cfg_snapshot
        .model_for(HeuristicNode::Apprise)
        .unwrap_or_default();
    let timeout_ms = args
        .transport
        .resolve_timeout_ms_for_model(env, stored, apprise_model)?;
    let apprise_opts = AppriseOptions {
        threshold,
        timeout_ms,
        max_canons_per_call: tuning.max_canons_per_call,
        max_concurrent_calls: tuning.max_concurrent_calls,
    };

    telemetry
        .run_stage(PipelineStage::Apprise, |scope| match backend {
            ClosureBackend::Hermetic { provider, .. } => {
                let instrumented = scope.instrument_provider(*provider);
                execute_apprise(&apprise_opts, classified, snapshot, &instrumented)
            }
            ClosureBackend::LiveDisk { .. } => {
                let active = live_provider.ok_or(crate::apprise::AppriseError::MissingConfig)?;
                let instrumented = scope.instrument_provider(active);
                execute_apprise(&apprise_opts, classified, snapshot, &instrumented)
            }
        })
        .map_err(|err| CliError::usage(err.to_string()))
}
