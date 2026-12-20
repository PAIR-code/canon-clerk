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

//! JIT `[survey, configure, screen, apprise, advise]` execution tail for `canon-clerk advise`.

use super::AdviseArgs;
use super::guards::{invalidate_overridden_namespaces, required_closure_nodes};
use crate::advise::{AdviseOptions, execute_advise};
use crate::apprise::{AppriseOptions, execute_apprise};
use crate::audit::resolve_canon_reference_paths;
use crate::caseload::{
    ApprisalStatus, Caseload, CaseloadAdvisory, CaseloadConfig, CaseloadSurvey,
    DEFAULT_ADVISE_THINKING_LEVEL, DEFAULT_GOOGLE_DISCRIMINATOR_MODEL,
    DEFAULT_GOOGLE_GENERATOR_MODEL, HeuristicNode, ScreeningOutcome,
};
use crate::cli::CliError;
use crate::cli::apprise::guards::{resolve_apprise_batch_size, resolve_apprise_concurrency};
use crate::cli::apprise::render::AppriseThresholds;
use crate::cli::closure::ClosureBackend;
use crate::cli::provenance::StageDisposition;
use crate::cli::runners::{
    build_live_model_provider, resolve_closure_branch_b_options, run_branch_b_configure,
};
use crate::cli::screen::{map_screen_error, screen_disposition_for_outcome};
use crate::cli::survey::map_survey_error;
use crate::configure::{ConfigureScope, StoredConfig, can_fast_forward_existing_config};
use crate::discover::WorkspaceSnapshot;
use crate::provider::StructuredModelProvider;
use crate::screen::{ScreenOptions, execute_screen};
use crate::survey::execute_survey_on_disk;
use crate::telemetry::{PipelineStage, TelemetrySession};
use std::collections::{BTreeMap, BTreeSet};

/// Terminal outcome of the JIT `[survey, configure, screen, apprise, advise]` tail.
pub(super) enum AdviseJitOutcome {
    Completed {
        caseload: Caseload,
        survey_disp: StageDisposition,
        configure_disp: StageDisposition,
        screen_disp: StageDisposition,
        apprise_disp: StageDisposition,
        advise_disp: StageDisposition,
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

fn resolve_advise_survey(
    args: &AdviseArgs,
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
    caseload.advisory = None;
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
    reason = "Internal stage helper threading CLI args, env, stored config, thresholds, caseload, workspace, backend, and telemetry"
)]
pub(super) fn execute_jit_apprisal_and_advise(
    args: &AdviseArgs,
    env: &BTreeMap<String, String>,
    stored_config: Option<StoredConfig>,
    thresholds: AppriseThresholds,
    caseload: Caseload,
    snapshot: &mut WorkspaceSnapshot,
    backend: &ClosureBackend<'_>,
    telemetry: &TelemetrySession<'_>,
) -> Result<AdviseJitOutcome, CliError> {
    let (mut caseload, survey_disp) =
        resolve_advise_survey(args, env, caseload, backend, telemetry)?;
    invalidate_overridden_namespaces(args, &mut caseload);

    if let Some(early) = check_pre_populated_short_circuits(&caseload, survey_disp) {
        return Ok(early);
    }

    let required_nodes = required_closure_nodes(&caseload);
    let configure_options = resolve_closure_branch_b_options(
        &args.provider,
        args.models.resolve_node_models()?,
        ConfigureScope::closure(required_nodes),
        stored_config,
        env,
    )?;
    let (max_canons_per_call, max_concurrent_calls, retry_policy) =
        resolve_jit_tuning(args, env, configure_options.stored_config.as_ref())?;
    let config_was_present =
        can_fast_forward_existing_config(&configure_options, caseload.config.as_ref());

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

    let (screened, screen_disp) = resolve_screen_stage(
        args,
        env,
        configure_options.stored_config.as_ref(),
        thresholds.screen,
        configured,
        live_provider.as_ref(),
        backend,
        telemetry,
    )?;

    if let Some(gated) = check_screen_gate(&screened, survey_disp, configure_disp, screen_disp) {
        return Ok(gated);
    }

    let (apprised, apprise_disp) = resolve_apprise_stage(
        args,
        env,
        configure_options.stored_config.as_ref(),
        &cfg_snapshot,
        thresholds.apprise,
        max_canons_per_call,
        max_concurrent_calls,
        screened,
        snapshot,
        live_provider.as_ref(),
        backend,
        telemetry,
    )?;

    if apprised
        .apprisal
        .as_ref()
        .is_some_and(|a| a.applicable_count() == 0)
    {
        return Ok(build_empty_applicable_outcome(
            apprised,
            survey_disp,
            configure_disp,
            screen_disp,
            apprise_disp,
        ));
    }

    hydrate_applicable_references(&apprised, snapshot, backend);

    let enriched = run_advise_stage(
        args,
        env,
        configure_options.stored_config.as_ref(),
        &cfg_snapshot,
        apprised,
        snapshot,
        live_provider.as_ref(),
        backend,
        telemetry,
    )?;

    Ok(AdviseJitOutcome::Completed {
        caseload: enriched,
        survey_disp,
        configure_disp,
        screen_disp,
        apprise_disp,
        advise_disp: StageDisposition::Executed,
    })
}

fn resolve_jit_tuning(
    args: &AdviseArgs,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
) -> Result<(Option<usize>, Option<usize>, crate::provider::RetryPolicy), CliError> {
    let max_canons = resolve_apprise_batch_size(args.apprise_batch_size, env, stored)?;
    let max_concurrent = resolve_apprise_concurrency(args.apprise_concurrency, env, stored)?;
    let retry_policy = args.transport.resolve_retry_policy(env, stored)?;
    Ok((max_canons, max_concurrent, retry_policy))
}

fn check_pre_populated_short_circuits(
    caseload: &Caseload,
    survey_disp: StageDisposition,
) -> Option<AdviseJitOutcome> {
    if let Some(gated) = check_screen_gate(
        caseload,
        survey_disp,
        StageDisposition::PrePopulated,
        StageDisposition::PrePopulated,
    ) {
        return Some(gated);
    }
    if caseload
        .apprisal
        .as_ref()
        .is_some_and(|a| a.applicable_count() == 0)
    {
        return Some(build_empty_applicable_outcome(
            caseload.clone(),
            survey_disp,
            StageDisposition::PrePopulated,
            StageDisposition::PrePopulated,
            StageDisposition::PrePopulated,
        ));
    }
    None
}

fn check_screen_gate(
    caseload: &Caseload,
    survey_disp: StageDisposition,
    configure_disp: StageDisposition,
    screen_disp: StageDisposition,
) -> Option<AdviseJitOutcome> {
    let scr = caseload.screening.as_ref()?;
    match scr.outcome {
        ScreeningOutcome::Adversarial => Some(AdviseJitOutcome::HaltedAdversarial {
            caseload: caseload.clone(),
            survey_disp,
            configure_disp,
            screen_disp,
        }),
        ScreeningOutcome::OutOfScope | ScreeningOutcome::NonActionable => {
            Some(AdviseJitOutcome::ShortCircuitedNonEligible {
                caseload: caseload.clone(),
                survey_disp,
                configure_disp,
                screen_disp,
            })
        }
        ScreeningOutcome::Eligible => None,
    }
}

fn build_empty_applicable_outcome(
    caseload: Caseload,
    survey_disp: StageDisposition,
    configure_disp: StageDisposition,
    screen_disp: StageDisposition,
    apprise_disp: StageDisposition,
) -> AdviseJitOutcome {
    let inquiry_kind = caseload.screening.as_ref().map(|s| s.kind);
    let survey_files = caseload
        .survey
        .as_ref()
        .map(|s| s.files.keys().cloned().collect())
        .unwrap_or_default();
    let enriched = caseload.with_advisory(CaseloadAdvisory::empty(inquiry_kind, survey_files));
    AdviseJitOutcome::Completed {
        caseload: enriched,
        survey_disp,
        configure_disp,
        screen_disp,
        apprise_disp,
        advise_disp: StageDisposition::SkippedEmptyApplicable,
    }
}

fn hydrate_applicable_references(
    caseload: &Caseload,
    snapshot: &mut WorkspaceSnapshot,
    backend: &ClosureBackend<'_>,
) {
    let ClosureBackend::LiveDisk { workspace_root } = backend else {
        return;
    };
    let Some(apprisal) = caseload.apprisal.as_ref() else {
        return;
    };
    let mut ref_paths = BTreeSet::new();
    for (canon_ref, assessment) in &apprisal.assessments {
        if assessment.apprisal_status != ApprisalStatus::Applicable {
            continue;
        }
        if let Some(canon) = snapshot.canons.get(canon_ref) {
            for ref_path in resolve_canon_reference_paths(canon, snapshot) {
                ref_paths.insert(ref_path);
            }
        }
    }
    if !ref_paths.is_empty() {
        let collected: Vec<String> = ref_paths.into_iter().collect();
        snapshot.populate_file_contents_from_disk(workspace_root, &collected);
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal stage helper threading CLI args, env, stored config, threshold, caseload, provider, backend, and telemetry"
)]
fn resolve_screen_stage(
    args: &AdviseArgs,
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
        .unwrap_or(DEFAULT_GOOGLE_DISCRIMINATOR_MODEL)
        .to_string();
    let screen_timeout = args
        .transport
        .resolve_timeout_for_model(env, stored, &screen_model)?;
    let screen_opts = ScreenOptions {
        model: screen_model,
        threshold: screen_threshold,
        timeout: screen_timeout,
    };
    let active_provider = select_provider(backend, live_provider, "screen")?;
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

#[allow(
    clippy::too_many_arguments,
    reason = "Internal stage helper threading CLI args, env, config, tuning, caseload, snapshot, provider, backend, and telemetry"
)]
fn resolve_apprise_stage(
    args: &AdviseArgs,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
    cfg_snapshot: &CaseloadConfig,
    threshold: f64,
    max_canons_per_call: Option<usize>,
    max_concurrent_calls: Option<usize>,
    screened: Caseload,
    snapshot: &WorkspaceSnapshot,
    live_provider: Option<&crate::provider::MultiModelProvider>,
    backend: &ClosureBackend<'_>,
    telemetry: &TelemetrySession<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if screened.apprisal.is_some() {
        return Ok((screened, StageDisposition::PrePopulated));
    }
    let apprise_model = cfg_snapshot
        .model_for(HeuristicNode::Apprise)
        .unwrap_or(DEFAULT_GOOGLE_DISCRIMINATOR_MODEL);
    let timeout = args
        .transport
        .resolve_timeout_for_model(env, stored, apprise_model)?;
    let apprise_opts = AppriseOptions {
        model: apprise_model.to_string(),
        threshold,
        timeout,
        max_canons_per_call,
        max_concurrent_calls,
    };
    let active_provider = select_provider(backend, live_provider, "apprise")?;
    let out = telemetry
        .run_stage(PipelineStage::Apprise, |scope| {
            let instrumented = scope.instrument_provider(active_provider);
            execute_apprise(&apprise_opts, screened, snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))?;
    Ok((out, StageDisposition::Executed))
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal stage helper threading CLI args, env, config, caseload, snapshot, provider, backend, and telemetry"
)]
fn run_advise_stage(
    args: &AdviseArgs,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
    cfg_snapshot: &CaseloadConfig,
    apprised: Caseload,
    snapshot: &WorkspaceSnapshot,
    live_provider: Option<&crate::provider::MultiModelProvider>,
    backend: &ClosureBackend<'_>,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    let advise_node = cfg_snapshot.node(HeuristicNode::Advise);
    let advise_model = advise_node
        .map(|n| n.model.as_str())
        .unwrap_or(DEFAULT_GOOGLE_GENERATOR_MODEL);
    let (thinking_level, reasoning_budget) = advise_node
        .map_or((Some(DEFAULT_ADVISE_THINKING_LEVEL), None), |n| {
            n.effective_advise_thinking()
        });
    let timeout = args
        .transport
        .resolve_timeout_for_model(env, stored, advise_model)?;
    let advise_opts = AdviseOptions {
        model: advise_model.to_string(),
        thinking_level,
        reasoning_budget,
        timeout,
    };
    let active_provider = select_provider(backend, live_provider, "advise")?;
    telemetry
        .run_stage(PipelineStage::Advise, |scope| {
            let instrumented = scope.instrument_provider(active_provider);
            execute_advise(&advise_opts, apprised, snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))
}

fn select_provider<'a>(
    backend: &'a ClosureBackend<'a>,
    live_provider: Option<&'a crate::provider::MultiModelProvider>,
    stage: &str,
) -> Result<&'a dyn StructuredModelProvider, CliError> {
    match backend {
        ClosureBackend::Hermetic { provider, .. } => Ok(*provider),
        ClosureBackend::LiveDisk { .. } => live_provider
            .map(|p| p as &dyn StructuredModelProvider)
            .ok_or_else(|| {
                CliError::usage(format!(
                    "Cannot execute `{stage}` without a resolved live provider.\n  \
                     Hint: Run `canon-clerk configure` first or pass `--provider <slug>` / `--advise-model <PROVIDER:MODEL>`."
                ))
            }),
    }
}
