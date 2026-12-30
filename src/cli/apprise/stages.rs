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
use crate::caseload::{Caseload, CaseloadSurvey, HeuristicNode, IntakeScope, ScreeningOutcome};
use crate::cli::CliError;
use crate::cli::args::CanonSelectionArgs;
use crate::cli::provenance::StageDisposition;
use crate::cli::scheduler::feeders::{
    EnvironmentOptionsRequest, build_live_model_provider, map_discover_error,
    resolve_closure_environment_options, run_environment_configure,
};
use crate::cli::scheduler::{ClosureBackend, has_provider_overrides, merge_metadata_onto_intake};
use crate::cli::screen::{map_screen_error, screen_disposition_for_outcome};
use crate::cli::survey::map_survey_error;
use crate::configure::{ConfigureScope, StoredConfig, can_fast_forward_existing_config};
use crate::discover::{DiscoverOptions, WorkspaceSnapshot, execute_discover};
use crate::intake::{IntakeError, IntakeOptions, execute_intake};
use crate::screen::{ScreenOptions, execute_screen};
use crate::survey::execute_survey_on_disk;
use crate::telemetry::{PipelineStage, TelemetrySession};
use std::collections::BTreeMap;

/// Terminal outcome of the JIT `[survey, configure, screen, apprise]` tail of `canon-clerk apprise`.
pub(super) enum AppriseJitOutcome {
    Completed {
        caseload: Caseload,
        survey_disp: StageDisposition,
        configure_disp: StageDisposition,
        screen_disp: StageDisposition,
    },
    ShortCircuitedNonEligible {
        caseload: Caseload,
        survey_disp: StageDisposition,
        configure_disp: StageDisposition,
        screen_disp: StageDisposition,
    },
    HaltedAdversarial {
        caseload: Caseload,
        survey_disp: StageDisposition,
        configure_disp: StageDisposition,
        screen_disp: StageDisposition,
    },
}

pub(crate) fn resolve_apprise_intake(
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
            existing.screening = None;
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

pub(crate) fn resolve_apprise_discover(
    canons: &CanonSelectionArgs,
    inline_canons: &BTreeMap<String, String>,
    mut caseload: Caseload,
    snapshot: &WorkspaceSnapshot,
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
        include_standard_canons: canons.include_standard_canons(),
        include_workspace_canons: canons.include_workspace_canons(),
        inline_canons: inline_canons.clone(),
    };

    let updated = telemetry.run_stage(PipelineStage::Discover, |_scope| {
        execute_discover(&discover_opts, caseload, snapshot).map_err(map_discover_error)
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
    caseload.screening = None;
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
fn resolve_apprise_screen(
    args: &AppriseArgs,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
    screen_threshold: f64,
    configured: Caseload,
    live_provider: Option<&crate::provider::MultiModelProvider>,
    backend: &ClosureBackend<'_>,
    telemetry: &TelemetrySession<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if configured.screening.is_some() {
        return Ok((configured, StageDisposition::PrePopulated));
    }
    let screen_model = configured
        .config
        .as_ref()
        .and_then(|c| c.model_for(HeuristicNode::Screen))
        .unwrap_or(crate::caseload::DEFAULT_GOOGLE_DISCRIMINATOR_MODEL)
        .to_string();
    let screen_timeout = args
        .transport
        .resolve_timeout_for_model(env, stored, &screen_model)?;
    let screen_opts = ScreenOptions {
        model: screen_model,
        threshold: screen_threshold,
        timeout: screen_timeout,
    };
    let active_provider: &dyn crate::provider::StructuredModelProvider = match backend {
        ClosureBackend::Hermetic { provider, .. } => *provider,
        ClosureBackend::LiveDisk { .. } => live_provider.ok_or_else(|| {
            CliError::usage(
                "Cannot execute `screen` without a resolved live provider.\n  \
                 Hint: Run `canon-clerk configure` first or pass `--provider <slug>` / `--screen-model <PROVIDER:MODEL>`.",
            )
        })?,
    };
    let out = telemetry
        .run_stage(PipelineStage::Screen, |scope| {
            let instrumented = scope.instrument_provider(active_provider);
            execute_screen(&screen_opts, configured, &instrumented)
        })
        .map_err(map_screen_error)?;
    let disp = out
        .screening
        .as_ref()
        .map_or(StageDisposition::Executed, |s| {
            screen_disposition_for_outcome(s.outcome)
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
pub(super) fn execute_jit_survey_configure_screen_and_apprise(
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

    let configure_options = resolve_closure_environment_options(EnvironmentOptionsRequest {
        provider: &args.provider,
        node_models: args.models.resolve_node_models()?,
        scope: ConfigureScope::closure([HeuristicNode::Screen, HeuristicNode::Apprise]),
        stored_config,
        env,
    })?;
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
    if args.screen_threshold.is_some()
        || args.models.screen_model.is_some()
        || has_provider_overrides(&args.provider)
    {
        caseload.screening = None;
    }

    let configured = run_environment_configure(&configure_options, Some(caseload), telemetry)?;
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

    let (screened, screen_disp) = resolve_apprise_screen(
        args,
        env,
        configure_options.stored_config.as_ref(),
        thresholds.screen,
        configured,
        live_provider.as_ref(),
        backend,
        telemetry,
    )?;

    if let Some(scr) = screened.screening.as_ref() {
        match scr.outcome {
            ScreeningOutcome::Adversarial => {
                return Ok(AppriseJitOutcome::HaltedAdversarial {
                    caseload: screened,
                    survey_disp,
                    configure_disp,
                    screen_disp,
                });
            }
            ScreeningOutcome::OutOfScope | ScreeningOutcome::NonActionable => {
                return Ok(AppriseJitOutcome::ShortCircuitedNonEligible {
                    caseload: screened,
                    survey_disp,
                    configure_disp,
                    screen_disp,
                });
            }
            ScreeningOutcome::Eligible => {}
        }
    }

    let enriched = run_apprise_stage(
        args,
        env,
        configure_options.stored_config.as_ref(),
        &cfg_snapshot,
        thresholds.apprise,
        tuning,
        screened,
        snapshot,
        live_provider.as_ref(),
        backend,
        telemetry,
    )?;

    Ok(AppriseJitOutcome::Completed {
        caseload: enriched,
        survey_disp,
        configure_disp,
        screen_disp,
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
    screened: Caseload,
    snapshot: &WorkspaceSnapshot,
    live_provider: Option<&crate::provider::MultiModelProvider>,
    backend: &ClosureBackend<'_>,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    let apprise_model = cfg_snapshot
        .model_for(HeuristicNode::Apprise)
        .unwrap_or(crate::caseload::DEFAULT_GOOGLE_DISCRIMINATOR_MODEL);
    let timeout = args
        .transport
        .resolve_timeout_for_model(env, stored, apprise_model)?;
    let apprise_opts = AppriseOptions {
        model: apprise_model.to_string(),
        threshold,
        timeout,
        max_canons_per_call: tuning.max_canons_per_call,
        max_concurrent_calls: tuning.max_concurrent_calls,
    };
    let active_provider: &dyn crate::provider::StructuredModelProvider = match backend {
        ClosureBackend::Hermetic { provider, .. } => *provider,
        ClosureBackend::LiveDisk { .. } => live_provider.ok_or_else(|| {
            CliError::usage(
                "Cannot execute `apprise` screening without a resolved live provider.\n  \
                 Hint: Run `canon-clerk configure` first or invoke `canon-clerk apprise` directly to resolve configuration JIT.",
            )
        })?,
    };

    telemetry
        .run_stage(PipelineStage::Apprise, |scope| {
            let instrumented = scope.instrument_provider(active_provider);
            execute_apprise(&apprise_opts, screened, snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))
}
