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

//! Guarded Branch A, JIT Branch B, and `docket` → `admit` → `dismiss` → `vet` execution steps for `canon-clerk vet`.

use super::VetArgs;
use super::guards::{has_admit_cli_overrides, has_docket_cli_overrides, resolve_vet_concurrency};
use super::stage_steps::{
    execute_vet_admit_step, execute_vet_dismiss_step, execute_vet_docket_step,
};
use crate::admit::AdmitOptions;
use crate::caseload::{
    Caseload, CaseloadConfig, CaseloadDismissal, CaseloadEvidence, CaseloadVetting, HeuristicNode,
};
use crate::cli::CliError;
use crate::cli::admit::guards::resolve_admit_concurrency;
use crate::cli::closure::ClosureBackend;
use crate::cli::dismiss::resolve_dismiss_concurrency;
use crate::cli::docket::guards::{resolve_docket_batch_size, resolve_docket_concurrency};
use crate::cli::hydration::{
    materialize_base_workspace_references, populate_live_case_and_reference_snapshots,
};
use crate::cli::provenance::StageDisposition;
use crate::cli::runners::{
    build_live_model_provider, resolve_closure_branch_b_options, run_branch_b_configure,
};
use crate::configure::{ConfigureScope, StoredConfig, can_fast_forward_existing_config};
use crate::discover::WorkspaceSnapshot;
use crate::dismiss::DismissOptions;
use crate::docket::DocketOptions;
use crate::provider::StructuredModelProvider;
use crate::telemetry::{PipelineStage, TelemetrySession};
use crate::vet::{VetOptions, execute_vet};
use std::collections::BTreeMap;

pub(super) struct VetCascadeOutcome {
    pub(super) caseload: Caseload,
    pub(super) configure_disp: StageDisposition,
    pub(super) docket_disp: StageDisposition,
    pub(super) admit_disp: StageDisposition,
    pub(super) dismiss_disp: StageDisposition,
    pub(super) vet_disp: StageDisposition,
}

#[derive(Clone, Copy)]
pub(super) struct VetCascadeThresholds {
    pub(super) docket_threshold: f64,
    pub(super) admit_threshold: f64,
    pub(super) vet_threshold: f64,
}

fn try_pre_populated_short_circuit(
    caseload: &Caseload,
    docket_pre_populated: bool,
    evidence_pre_populated: bool,
) -> Option<VetCascadeOutcome> {
    if evidence_pre_populated
        && caseload
            .evidence
            .as_ref()
            .is_some_and(|ev| ev.active_cases.is_empty())
    {
        let cfg_disp = if caseload.config.is_some() {
            StageDisposition::PrePopulated
        } else {
            StageDisposition::SkippedZeroEvidence
        };
        let doc_disp = if caseload.docket.is_some() {
            StageDisposition::PrePopulated
        } else {
            StageDisposition::SkippedZeroEvidence
        };
        return Some(VetCascadeOutcome {
            caseload: caseload
                .clone()
                .with_dismissal(CaseloadDismissal::default())
                .with_vetting(CaseloadVetting::default()),
            configure_disp: cfg_disp,
            docket_disp: doc_disp,
            admit_disp: StageDisposition::PrePopulated,
            dismiss_disp: StageDisposition::SkippedZeroEvidence,
            vet_disp: StageDisposition::SkippedZeroEvidence,
        });
    }

    if !evidence_pre_populated
        && docket_pre_populated
        && caseload
            .docket
            .as_ref()
            .is_some_and(|d| d.active_docket.is_empty())
    {
        let cfg_disp = if caseload.config.is_some() {
            StageDisposition::PrePopulated
        } else {
            StageDisposition::SkippedEmptyDocket
        };
        return Some(VetCascadeOutcome {
            caseload: caseload
                .clone()
                .with_evidence(CaseloadEvidence::default())
                .with_dismissal(CaseloadDismissal::default())
                .with_vetting(CaseloadVetting::default()),
            configure_disp: cfg_disp,
            docket_disp: StageDisposition::PrePopulated,
            admit_disp: StageDisposition::SkippedEmptyDocket,
            dismiss_disp: StageDisposition::SkippedEmptyDocket,
            vet_disp: StageDisposition::SkippedEmptyDocket,
        });
    }

    None
}

#[derive(Debug, Clone, Copy)]
struct VetPrePopulatedStages {
    docket: bool,
    evidence: bool,
    dismissal: bool,
}

fn build_vet_required_nodes(caseload: &Caseload, pre: VetPrePopulatedStages) -> Vec<HeuristicNode> {
    let mut required_nodes = Vec::new();
    if !pre.docket && !pre.evidence {
        if crate::classify::needs_pipeline_classification(caseload) {
            required_nodes.push(HeuristicNode::Classify);
        }
        required_nodes.push(HeuristicNode::Docket);
    }
    if !pre.evidence {
        required_nodes.push(HeuristicNode::Admit);
    }
    if !pre.dismissal {
        required_nodes.push(HeuristicNode::Dismiss);
    }
    required_nodes.push(HeuristicNode::Vet);
    required_nodes
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal stage helper threading CLI args, env, stored config, thresholds, caseload, workspace, backend, and telemetry"
)]
pub(super) fn execute_jit_configure_docket_admit_and_vet(
    args: &VetArgs,
    env: &BTreeMap<String, String>,
    stored_config: Option<StoredConfig>,
    thresholds: VetCascadeThresholds,
    mut caseload: Caseload,
    snapshot: &mut WorkspaceSnapshot,
    backend: &ClosureBackend<'_>,
    telemetry: &TelemetrySession<'_>,
) -> Result<VetCascadeOutcome, CliError> {
    let provider_changed = crate::cli::closure::is_provider_changed(
        args.provider.provider.as_deref(),
        caseload.config.as_ref(),
    );
    let docket_pre_populated =
        caseload.docket.is_some() && !has_docket_cli_overrides(args) && !provider_changed;
    let evidence_pre_populated = caseload.evidence.is_some()
        && !has_admit_cli_overrides(args)
        && !has_docket_cli_overrides(args)
        && !provider_changed;
    let dismissal_pre_populated = caseload.dismissal.is_some()
        && evidence_pre_populated
        && args.models.dismiss_model.is_none();

    if let Some(short_circuit) =
        try_pre_populated_short_circuit(&caseload, docket_pre_populated, evidence_pre_populated)
    {
        return Ok(short_circuit);
    }

    materialize_base_workspace_references(&caseload, snapshot, backend)?;

    let pre = VetPrePopulatedStages {
        docket: docket_pre_populated,
        evidence: evidence_pre_populated,
        dismissal: dismissal_pre_populated,
    };
    let required_nodes = build_vet_required_nodes(&caseload, pre);

    let configure_options = resolve_closure_branch_b_options(
        &args.provider,
        args.models.resolve_node_models()?,
        ConfigureScope::closure(required_nodes),
        stored_config,
        env,
    )?;
    let stored = configure_options.stored_config.as_ref();
    let retry_policy = args.transport.resolve_retry_policy(env, stored)?;
    let config_was_present =
        can_fast_forward_existing_config(&configure_options, caseload.config.as_ref());
    if !dismissal_pre_populated {
        caseload.dismissal = None;
    }
    caseload.vetting = None;
    caseload.verdict = None;

    let configured = run_branch_b_configure(&configure_options, Some(caseload), telemetry)?;
    let cfg_snapshot = configured.config.clone().unwrap_or_default();
    let (docket_opts, admit_opts, dismiss_opts, vet_opts) =
        resolve_vet_cascade_stage_opts(args, env, stored, thresholds, &cfg_snapshot)?;
    let live_instance;
    let active_provider: &dyn StructuredModelProvider = match backend {
        ClosureBackend::Hermetic { provider, .. } => *provider,
        ClosureBackend::LiveDisk { .. } => {
            live_instance =
                build_live_model_provider(&configure_options, &cfg_snapshot, retry_policy)?;
            &live_instance
        }
    };
    let configure_disp = if config_was_present {
        StageDisposition::PrePopulated
    } else {
        StageDisposition::Executed
    };

    let configured = if docket_pre_populated || evidence_pre_populated {
        configured
    } else {
        crate::cli::classify::run_lazy_pipeline_classify(
            configured,
            &args.classify,
            env,
            configure_options.stored_config.as_ref(),
            docket_opts.timeout,
            snapshot,
            backend,
            active_provider,
            telemetry,
        )?
    };

    execute_configured_vet_spine(
        configured,
        configure_disp,
        pre,
        (&docket_opts, &admit_opts, &dismiss_opts, &vet_opts),
        snapshot,
        backend,
        active_provider,
        telemetry,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal spine runner threading pre-resolved stage options, workspace snapshot, backend, provider, and telemetry"
)]
fn execute_configured_vet_spine(
    configured: Caseload,
    configure_disp: StageDisposition,
    pre: VetPrePopulatedStages,
    stage_opts: (&DocketOptions, &AdmitOptions, &DismissOptions, &VetOptions),
    snapshot: &mut WorkspaceSnapshot,
    backend: &ClosureBackend<'_>,
    provider: &dyn StructuredModelProvider,
    telemetry: &TelemetrySession<'_>,
) -> Result<VetCascadeOutcome, CliError> {
    let (docket_pre_populated, evidence_pre_populated, dismissal_pre_populated) =
        (pre.docket, pre.evidence, pre.dismissal);
    let (docket_opts, admit_opts, dismiss_opts, vet_opts) = stage_opts;

    let (after_docket, docket_disp) = execute_vet_docket_step(
        configured,
        evidence_pre_populated || docket_pre_populated,
        docket_opts,
        snapshot,
        provider,
        telemetry,
    )?;

    if !evidence_pre_populated
        && after_docket
            .docket
            .as_ref()
            .is_some_and(|d| d.active_docket.is_empty())
    {
        return Ok(VetCascadeOutcome {
            caseload: after_docket
                .with_evidence(CaseloadEvidence::default())
                .with_dismissal(CaseloadDismissal::default())
                .with_vetting(CaseloadVetting::default()),
            configure_disp,
            docket_disp,
            admit_disp: StageDisposition::SkippedEmptyDocket,
            dismiss_disp: StageDisposition::SkippedEmptyDocket,
            vet_disp: StageDisposition::SkippedEmptyDocket,
        });
    }

    let (after_admit, admit_disp) = execute_vet_admit_step(
        after_docket,
        evidence_pre_populated,
        admit_opts,
        snapshot,
        backend,
        provider,
        telemetry,
    )?;

    if after_admit
        .evidence
        .as_ref()
        .is_some_and(|ev| ev.active_cases.is_empty())
    {
        return Ok(VetCascadeOutcome {
            caseload: after_admit
                .with_dismissal(CaseloadDismissal::default())
                .with_vetting(CaseloadVetting::default()),
            configure_disp,
            docket_disp,
            admit_disp,
            dismiss_disp: StageDisposition::SkippedZeroEvidence,
            vet_disp: StageDisposition::SkippedZeroEvidence,
        });
    }

    populate_live_case_and_reference_snapshots(
        &after_admit,
        snapshot,
        backend,
        vet_opts.diff_head_lines,
    )?;

    let (after_dismiss, dismiss_disp) = execute_vet_dismiss_step(
        after_admit,
        dismissal_pre_populated,
        dismiss_opts,
        snapshot,
        provider,
        telemetry,
    )?;

    if let Some(dm) = after_dismiss.dismissal.as_ref()
        && dm.retained_cases.is_empty()
    {
        let vet_disp = if dm.is_all_dismissed() {
            StageDisposition::SkippedAllDismissed
        } else {
            StageDisposition::SkippedNoRetainedCases
        };
        return Ok(VetCascadeOutcome {
            caseload: after_dismiss.with_vetting(CaseloadVetting::default()),
            configure_disp,
            docket_disp,
            admit_disp,
            dismiss_disp,
            vet_disp,
        });
    }

    let after_vet = telemetry
        .run_stage(PipelineStage::Vet, |scope| {
            let instrumented = scope.instrument_provider(provider);
            execute_vet(vet_opts, after_dismiss, snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))?;

    Ok(VetCascadeOutcome {
        caseload: after_vet,
        configure_disp,
        docket_disp,
        admit_disp,
        dismiss_disp,
        vet_disp: StageDisposition::Executed,
    })
}

struct VetCascadeStageInputs {
    thresholds: VetCascadeThresholds,
    explicit_timeout: Option<std::time::Duration>,
    explicit_docket_batch_size: Option<usize>,
    docket_concurrency: Option<usize>,
    admit_concurrency: Option<usize>,
    dismiss_concurrency: Option<std::num::NonZeroUsize>,
    vet_concurrency: Option<usize>,
    diff_head_lines: usize,
}

fn resolve_vet_cascade_stage_opts(
    args: &VetArgs,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
    thresholds: VetCascadeThresholds,
    cfg_snapshot: &CaseloadConfig,
) -> Result<(DocketOptions, AdmitOptions, DismissOptions, VetOptions), CliError> {
    let explicit_docket_batch_size =
        resolve_docket_batch_size(args.docket_batch_size, env, stored)?;
    let docket_concurrency = resolve_docket_concurrency(args.docket_concurrency, env, stored)?;
    let admit_concurrency = resolve_admit_concurrency(args.admit_concurrency, env, stored)?;
    let dismiss_concurrency = resolve_dismiss_concurrency(args.dismiss_concurrency, env, stored)?;
    let vet_concurrency = resolve_vet_concurrency(args.vet_concurrency, env, stored)?;
    let explicit_timeout = args.transport.resolve_explicit_timeout(env, stored)?;
    let diff_head_lines = args.diff_context.resolve_diff_head_lines(env, stored)?;
    Ok(build_vet_cascade_stage_opts(
        cfg_snapshot,
        VetCascadeStageInputs {
            thresholds,
            explicit_timeout,
            explicit_docket_batch_size,
            docket_concurrency,
            admit_concurrency,
            dismiss_concurrency,
            vet_concurrency,
            diff_head_lines,
        },
    ))
}

fn build_vet_cascade_stage_opts(
    cfg_snapshot: &crate::caseload::CaseloadConfig,
    inputs: VetCascadeStageInputs,
) -> (DocketOptions, AdmitOptions, DismissOptions, VetOptions) {
    let docket_model = cfg_snapshot
        .model_for(HeuristicNode::Docket)
        .unwrap_or(crate::caseload::DEFAULT_GOOGLE_DISCRIMINATOR_MODEL);
    let admit_model = cfg_snapshot
        .model_for(HeuristicNode::Admit)
        .unwrap_or(crate::caseload::DEFAULT_GOOGLE_DISCRIMINATOR_MODEL);
    let dismiss_model = cfg_snapshot
        .model_for(HeuristicNode::Dismiss)
        .unwrap_or(crate::caseload::DEFAULT_GOOGLE_DISCRIMINATOR_MODEL);
    let vet_model = cfg_snapshot
        .model_for(HeuristicNode::Vet)
        .unwrap_or(crate::caseload::DEFAULT_GOOGLE_DISCRIMINATOR_MODEL);
    let docket_opts = DocketOptions {
        model: docket_model.to_string(),
        threshold: inputs.thresholds.docket_threshold,
        timeout: inputs
            .explicit_timeout
            .unwrap_or_else(|| crate::provider::default_timeout_for_model(docket_model)),
        max_canons_per_call: inputs.explicit_docket_batch_size,
        max_concurrent_calls: inputs.docket_concurrency,
    };
    let admit_opts = AdmitOptions {
        model: admit_model.to_string(),
        threshold: inputs.thresholds.admit_threshold,
        timeout: inputs
            .explicit_timeout
            .unwrap_or_else(|| crate::provider::default_timeout_for_model(admit_model)),
        max_concurrent_calls: inputs.admit_concurrency,
        diff_head_lines: inputs.diff_head_lines,
    };
    let dismiss_opts = DismissOptions {
        model: dismiss_model.to_string(),
        timeout: inputs
            .explicit_timeout
            .unwrap_or_else(|| crate::provider::default_timeout_for_model(dismiss_model)),
        max_concurrent_calls: inputs.dismiss_concurrency,
        diff_head_lines: inputs.diff_head_lines,
        ..DismissOptions::default()
    };
    let vet_opts = VetOptions {
        model: vet_model.to_string(),
        threshold: inputs.thresholds.vet_threshold,
        timeout: inputs
            .explicit_timeout
            .unwrap_or_else(|| crate::provider::default_timeout_for_model(vet_model)),
        max_concurrent_calls: inputs.vet_concurrency,
        diff_head_lines: inputs.diff_head_lines,
        ..VetOptions::default()
    };
    (docket_opts, admit_opts, dismiss_opts, vet_opts)
}
