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

//! Guarded Branch A, JIT Branch B, and `docket` → `admit` → `dismiss` → `vet` → `audit` execution steps for `canon-clerk audit`.

use super::finalize::try_pre_populated_short_circuit;
use super::guards::{has_admit_cli_overrides, has_docket_cli_overrides, has_vet_cli_overrides};
use super::stage_options::{build_stage_options, compute_required_nodes};
use super::stage_steps::{
    execute_admit_step, execute_dismiss_step, execute_docket_step, execute_vet_and_audit_tail,
};
use super::{AuditArgs, OnMissingCredentials};
use crate::admit::AdmitOptions;
use crate::audit::AuditOptions;
use crate::caseload::{Caseload, CaseloadDismissal, CaseloadEvidence, CaseloadVerdict};
use crate::cli::CliError;
use crate::cli::closure::ClosureBackend;
use crate::cli::hydration::{
    materialize_base_workspace_references, populate_live_case_and_reference_snapshots,
};
use crate::cli::provenance::StageDisposition;
use crate::cli::runners::{resolve_closure_branch_b_options, run_branch_b_configure_checked};
use crate::configure::{
    ConfigureError, ConfigureScope, StoredConfig, can_fast_forward_existing_config,
    resolve_provider_connections,
};
use crate::discover::WorkspaceSnapshot;
use crate::dismiss::DismissOptions;
use crate::docket::DocketOptions;
use crate::provider::{MultiModelProvider, StructuredModelProvider};
use crate::telemetry::TelemetrySession;
use crate::vet::VetOptions;
use std::collections::BTreeMap;

pub(super) enum AuditCascadeResult {
    Completed(AuditCascadeOutcome),
    SkippedMissingCredentials {
        caseload: Caseload,
        missing_provider_slug: String,
    },
}

pub(super) struct AuditCascadeOutcome {
    pub(super) caseload: Caseload,
    pub(super) configure_disp: StageDisposition,
    pub(super) docket_disp: StageDisposition,
    pub(super) admit_disp: StageDisposition,
    pub(super) dismiss_disp: StageDisposition,
    pub(super) vet_disp: StageDisposition,
    pub(super) audit_disp: StageDisposition,
}

#[derive(Clone, Copy)]
pub(crate) struct AuditCascadeThresholds {
    pub(crate) docket_threshold: f64,
    pub(crate) admit_threshold: f64,
    pub(crate) vet_threshold: f64,
    pub(crate) audit_threshold: f64,
}

struct PrePopulatedFlags {
    docket: bool,
    evidence: bool,
    dismissal: bool,
    vetting: bool,
}

impl PrePopulatedFlags {
    fn compute(args: &AuditArgs, caseload: &Caseload) -> Self {
        let provider_changed = crate::cli::closure::is_provider_changed(
            args.provider.provider.as_deref(),
            caseload.config.as_ref(),
        );
        let docket =
            caseload.docket.is_some() && !has_docket_cli_overrides(args) && !provider_changed;
        let evidence = caseload.evidence.is_some()
            && !has_admit_cli_overrides(args)
            && !has_docket_cli_overrides(args)
            && !provider_changed;
        let dismissal =
            caseload.dismissal.is_some() && evidence && args.models.dismiss_model.is_none();
        let vetting = caseload.vetting.is_some() && evidence && !has_vet_cli_overrides(args);
        Self {
            docket,
            evidence,
            dismissal,
            vetting,
        }
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal helper running lazy classify before docket in audit cascade"
)]
fn maybe_classify_before_docket(
    skip: bool,
    configured: Caseload,
    args: &AuditArgs,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
    timeout: std::time::Duration,
    snapshot: &WorkspaceSnapshot,
    backend: &ClosureBackend<'_>,
    provider: &dyn StructuredModelProvider,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    if skip {
        Ok(configured)
    } else {
        crate::cli::classify::run_lazy_pipeline_classify(
            configured,
            &args.classify,
            env,
            stored,
            timeout,
            snapshot,
            backend,
            provider,
            telemetry,
        )
    }
}

fn required_nodes_with_classify(
    caseload: &Caseload,
    pre: &PrePopulatedFlags,
) -> Vec<crate::caseload::HeuristicNode> {
    let mut nodes = compute_required_nodes(pre.docket, pre.evidence, pre.dismissal, pre.vetting);
    if !pre.docket
        && !pre.evidence
        && !pre.vetting
        && crate::classify::needs_pipeline_classification(caseload)
    {
        nodes.insert(0, crate::caseload::HeuristicNode::Classify);
    }
    nodes
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal stage helper threading CLI args, env, stored config, thresholds, caseload, workspace, backend, and telemetry"
)]
pub(super) fn execute_jit_configure_docket_admit_and_audit(
    args: &AuditArgs,
    env: &BTreeMap<String, String>,
    stored_config: Option<StoredConfig>,
    thresholds: AuditCascadeThresholds,
    mut caseload: Caseload,
    snapshot: &mut WorkspaceSnapshot,
    backend: &ClosureBackend<'_>,
    telemetry: &TelemetrySession<'_>,
) -> Result<AuditCascadeResult, CliError> {
    let pre = PrePopulatedFlags::compute(args, &caseload);
    if let Some(short_circuit) = try_pre_populated_short_circuit(
        &caseload,
        pre.docket,
        pre.evidence,
        pre.vetting,
        thresholds.audit_threshold,
    ) {
        return Ok(AuditCascadeResult::Completed(short_circuit));
    }

    materialize_base_workspace_references(&caseload, snapshot, backend)?;

    let required_nodes = required_nodes_with_classify(&caseload, &pre);

    let configure_options = resolve_closure_branch_b_options(
        &args.provider,
        args.models.resolve_node_models()?,
        ConfigureScope::closure(required_nodes),
        stored_config,
        env,
    )?;
    let stored = configure_options.stored_config.as_ref();
    let stage_opts = build_stage_options(args, env, stored, thresholds)?;
    let retry_policy = args.transport.resolve_retry_policy(env, stored)?;
    let explicit_timeout = args.transport.resolve_explicit_timeout(env, stored)?;

    let config_was_present =
        can_fast_forward_existing_config(&configure_options, caseload.config.as_ref());
    caseload.verdict = None;

    let configured = match run_configure_or_skip(
        &configure_options,
        caseload,
        args.on_missing_credentials,
        telemetry,
    )? {
        Ok(c) => c,
        Err(skipped) => return Ok(skipped),
    };
    let cfg_snapshot = configured.config.clone().unwrap_or_default();
    let docket_opts =
        stage_opts.docket_opts(&cfg_snapshot, thresholds.docket_threshold, explicit_timeout);
    let admit_opts = stage_opts.admit_opts(&cfg_snapshot, explicit_timeout);
    let dismiss_opts = stage_opts.dismiss_opts(&cfg_snapshot, explicit_timeout);
    let vet_opts = stage_opts.vet_opts(&cfg_snapshot, explicit_timeout);
    let audit_opts = stage_opts.audit_opts(&cfg_snapshot, explicit_timeout);
    let live_instance;
    let active_provider: &dyn StructuredModelProvider = match backend {
        ClosureBackend::Hermetic { provider, .. } => *provider,
        ClosureBackend::LiveDisk { .. } => match build_live_provider_or_skip(
            &configure_options,
            &cfg_snapshot,
            retry_policy,
            args.on_missing_credentials,
        )? {
            Ok(instance) => {
                live_instance = instance;
                &live_instance
            }
            Err(missing_provider_slug) => {
                return Ok(AuditCascadeResult::SkippedMissingCredentials {
                    caseload: configured,
                    missing_provider_slug,
                });
            }
        },
    };
    let configure_disp = if config_was_present {
        StageDisposition::PrePopulated
    } else {
        StageDisposition::Executed
    };

    let configured = maybe_classify_before_docket(
        pre.docket || pre.evidence || pre.vetting,
        configured,
        args,
        env,
        configure_options.stored_config.as_ref(),
        docket_opts.timeout,
        snapshot,
        backend,
        active_provider,
        telemetry,
    )?;

    execute_configured_spine(
        configured,
        configure_disp,
        pre,
        (
            &docket_opts,
            &admit_opts,
            &dismiss_opts,
            &vet_opts,
            &audit_opts,
        ),
        snapshot,
        backend,
        active_provider,
        telemetry,
    )
    .map(AuditCascadeResult::Completed)
}

fn run_configure_or_skip(
    configure_options: &crate::configure::ConfigureOptions,
    caseload: Caseload,
    on_missing: OnMissingCredentials,
    telemetry: &TelemetrySession<'_>,
) -> Result<Result<Caseload, AuditCascadeResult>, CliError> {
    match run_branch_b_configure_checked(configure_options, Some(caseload.clone()), telemetry) {
        Ok(c) => Ok(Ok(c)),
        Err(ConfigureError::MissingProviderApiKey { slug })
            if on_missing == OnMissingCredentials::Skip =>
        {
            Ok(Err(AuditCascadeResult::SkippedMissingCredentials {
                caseload,
                missing_provider_slug: slug,
            }))
        }
        Err(err) => Err(CliError::usage(err.to_string())),
    }
}

fn build_live_provider_or_skip(
    configure_options: &crate::configure::ConfigureOptions,
    cfg_snapshot: &crate::caseload::CaseloadConfig,
    retry_policy: crate::provider::RetryPolicy,
    on_missing: OnMissingCredentials,
) -> Result<Result<MultiModelProvider, String>, CliError> {
    match resolve_provider_connections(configure_options, cfg_snapshot) {
        Ok(connections) => Ok(Ok(MultiModelProvider::from_connections(
            connections,
            retry_policy,
        ))),
        Err(ConfigureError::MissingProviderApiKey { slug })
            if on_missing == OnMissingCredentials::Skip =>
        {
            Ok(Err(slug))
        }
        Err(err) => Err(CliError::usage(err.to_string())),
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal spine runner threading pre-resolved stage options, workspace snapshot, backend, provider, and telemetry"
)]
fn execute_configured_spine(
    configured: Caseload,
    configure_disp: StageDisposition,
    pre: PrePopulatedFlags,
    stage_opts: (
        &DocketOptions,
        &AdmitOptions,
        &DismissOptions,
        &VetOptions,
        &AuditOptions,
    ),
    snapshot: &mut WorkspaceSnapshot,
    backend: &ClosureBackend<'_>,
    provider: &dyn StructuredModelProvider,
    telemetry: &TelemetrySession<'_>,
) -> Result<AuditCascadeOutcome, CliError> {
    let (docket_opts, admit_opts, dismiss_opts, vet_opts, audit_opts) = stage_opts;

    let (after_docket, docket_disp) = execute_docket_step(
        configured,
        pre.evidence || pre.docket,
        docket_opts,
        snapshot,
        provider,
        telemetry,
    )?;

    if !pre.evidence
        && after_docket
            .docket
            .as_ref()
            .is_some_and(|d| d.active_docket.is_empty())
    {
        return Ok(AuditCascadeOutcome {
            caseload: after_docket
                .with_evidence(CaseloadEvidence::default())
                .with_dismissal(CaseloadDismissal::default())
                .with_verdict(CaseloadVerdict::default()),
            configure_disp,
            docket_disp,
            admit_disp: StageDisposition::SkippedEmptyDocket,
            dismiss_disp: StageDisposition::SkippedEmptyDocket,
            vet_disp: StageDisposition::SkippedEmptyDocket,
            audit_disp: StageDisposition::SkippedEmptyDocket,
        });
    }

    let (after_admit, admit_disp) = execute_admit_step(
        after_docket,
        pre.evidence,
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
        return Ok(AuditCascadeOutcome {
            caseload: after_admit
                .with_dismissal(CaseloadDismissal::default())
                .with_verdict(CaseloadVerdict::default()),
            configure_disp,
            docket_disp,
            admit_disp,
            dismiss_disp: StageDisposition::SkippedZeroEvidence,
            vet_disp: StageDisposition::SkippedZeroEvidence,
            audit_disp: StageDisposition::SkippedZeroEvidence,
        });
    }

    populate_live_case_and_reference_snapshots(
        &after_admit,
        snapshot,
        backend,
        vet_opts.diff_head_lines,
    )?;

    let (after_dismiss, dismiss_disp) = execute_dismiss_step(
        after_admit,
        pre.dismissal || pre.vetting,
        dismiss_opts,
        snapshot,
        provider,
        telemetry,
    )?;

    execute_vet_and_audit_tail(
        after_dismiss,
        configure_disp,
        docket_disp,
        admit_disp,
        dismiss_disp,
        pre.vetting,
        vet_opts,
        audit_opts,
        snapshot,
        provider,
        telemetry,
    )
}
