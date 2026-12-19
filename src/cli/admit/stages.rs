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

//! Guarded Branch A, JIT Branch B, upstream `docket`, and `admit` execution steps for `canon-clerk admit`.

use super::AdmitArgs;
use super::guards::{has_docket_cli_overrides, resolve_admit_concurrency};
use crate::admit::{AdmitOptions, execute_admit};
use crate::caseload::{Caseload, CaseloadEvidence, HeuristicNode};
use crate::cli::CliError;
use crate::cli::args::CanonSelectionArgs;
use crate::cli::closure::{
    ClosureBackend, has_filing_metadata_overrides, merge_metadata_onto_intake,
};
use crate::cli::docket::guards::{resolve_docket_batch_size, resolve_docket_concurrency};
use crate::cli::provenance::StageDisposition;
use crate::cli::runners::{
    build_live_model_provider, map_discover_error, resolve_closure_branch_b_options,
    run_branch_b_configure,
};
use crate::configure::{ConfigureScope, StoredConfig, can_fast_forward_existing_config};
use crate::discover::{DiscoverOptions, WorkspaceSnapshot, execute_discover};
use crate::docket::{DocketOptions, execute_docket};
use crate::intake::{IntakeError, IntakeOptions, execute_intake};
use crate::provider::StructuredModelProvider;
use crate::telemetry::{PipelineStage, TelemetrySession};
use std::collections::BTreeMap;

pub(super) struct CascadeOutcome {
    pub(super) caseload: Caseload,
    pub(super) configure_disp: StageDisposition,
    pub(super) docket_disp: StageDisposition,
    pub(super) admit_disp: StageDisposition,
}

pub(super) struct CascadeThresholds {
    pub(super) docket_threshold: f64,
    pub(super) admit_threshold: f64,
}

pub(super) fn resolve_admit_intake(
    intake_opts: &IntakeOptions,
    incoming: Option<Caseload>,
    telemetry: &TelemetrySession<'_>,
) -> Result<(Caseload, StageDisposition, bool), CliError> {
    if !intake_opts.has_designated_source() {
        let existing = incoming.ok_or_else(|| {
            CliError::usage("Missing upstream caseload or filing inputs for `admit`.")
        })?;
        return Ok((existing, StageDisposition::PrePopulated, false));
    }

    telemetry.run_stage(PipelineStage::Intake, |_scope| {
        execute_admit_intake_body(intake_opts, incoming)
    })
}

fn execute_admit_intake_body(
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
        let pr_meta_added = has_filing_metadata_overrides(intake_opts);
        let merged = merge_metadata_onto_intake(prev_intake, intake_opts);
        existing.docket = None;
        existing.evidence = None;
        existing.intake = Some(merged);
        if pr_meta_added {
            existing.discovery = None;
            existing.validation = None;
        }
        return Ok((existing.clone(), StageDisposition::Executed, pr_meta_added));
    }

    let mut updated = execute_intake(intake_opts, incoming).map_err(|err| match err {
        IntakeError::MissingInputSource | IntakeError::MalformedDiff(_) => {
            CliError::usage(err.to_string())
        }
    })?;
    updated.discovery = None;
    updated.validation = None;
    updated.docket = None;
    updated.evidence = None;
    Ok((updated, StageDisposition::Executed, true))
}

pub(super) fn resolve_admit_discover(
    canons: &CanonSelectionArgs,
    inline_canons: &BTreeMap<String, String>,
    mut caseload: Caseload,
    snapshot: &WorkspaceSnapshot,
    intake_changed: bool,
    telemetry: &TelemetrySession<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if caseload.discovery.is_some() && !intake_changed && canons.is_empty() {
        return Ok((caseload, StageDisposition::PrePopulated));
    }

    caseload.discovery = None;
    caseload.validation = None;
    caseload.docket = None;
    caseload.evidence = None;

    let discover_opts = DiscoverOptions {
        all_canons: canons.all_canons,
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

fn build_docket_and_admit_opts(
    args: &AdmitArgs,
    env: &BTreeMap<String, String>,
    stored_ref: Option<&StoredConfig>,
    cfg_snapshot: &crate::caseload::CaseloadConfig,
    thresholds: CascadeThresholds,
) -> Result<(DocketOptions, AdmitOptions), CliError> {
    let docket_batch_size = resolve_docket_batch_size(args.docket_batch_size, env, stored_ref)?;
    let docket_concurrency = resolve_docket_concurrency(args.docket_concurrency, env, stored_ref)?;
    let admit_concurrency = resolve_admit_concurrency(args.admit_concurrency, env, stored_ref)?;
    let docket_model = cfg_snapshot
        .model_for(HeuristicNode::Docket)
        .unwrap_or(crate::caseload::DEFAULT_GOOGLE_DISCRIMINATOR_MODEL);
    let admit_model = cfg_snapshot
        .model_for(HeuristicNode::Admit)
        .unwrap_or(crate::caseload::DEFAULT_GOOGLE_DISCRIMINATOR_MODEL);
    let docket_opts = DocketOptions {
        model: docket_model.to_string(),
        threshold: thresholds.docket_threshold,
        timeout: args
            .transport
            .resolve_timeout_for_model(env, stored_ref, docket_model)?,
        max_canons_per_call: docket_batch_size,
        max_concurrent_calls: docket_concurrency,
    };
    let admit_opts = AdmitOptions {
        model: admit_model.to_string(),
        threshold: thresholds.admit_threshold,
        timeout: args
            .transport
            .resolve_timeout_for_model(env, stored_ref, admit_model)?,
        max_concurrent_calls: admit_concurrency,
        diff_head_lines: args.diff_context.resolve_diff_head_lines(env, stored_ref)?,
    };
    Ok((docket_opts, admit_opts))
}

fn try_pre_populated_empty_docket(
    caseload: &Caseload,
    docket_pre_populated: bool,
) -> Option<CascadeOutcome> {
    if docket_pre_populated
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
        return Some(CascadeOutcome {
            caseload: caseload.clone().with_evidence(CaseloadEvidence::default()),
            configure_disp: cfg_disp,
            docket_disp: StageDisposition::PrePopulated,
            admit_disp: StageDisposition::SkippedEmptyDocket,
        });
    }
    None
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal stage helper threading CLI args, env, stored config, thresholds, caseload, workspace, backend, and telemetry"
)]
pub(super) fn execute_jit_configure_docket_and_admit(
    args: &AdmitArgs,
    env: &BTreeMap<String, String>,
    stored_config: Option<StoredConfig>,
    thresholds: CascadeThresholds,
    mut caseload: Caseload,
    snapshot: &mut WorkspaceSnapshot,
    backend: &ClosureBackend<'_>,
    telemetry: &TelemetrySession<'_>,
) -> Result<CascadeOutcome, CliError> {
    let docket_pre_populated = caseload.docket.is_some()
        && !has_docket_cli_overrides(args)
        && !crate::cli::closure::is_provider_changed(
            args.provider.provider.as_deref(),
            caseload.config.as_ref(),
        );

    if let Some(outcome) = try_pre_populated_empty_docket(&caseload, docket_pre_populated) {
        return Ok(outcome);
    }

    let mut required_nodes = vec![HeuristicNode::Admit];
    if !docket_pre_populated {
        required_nodes.insert(0, HeuristicNode::Docket);
        if crate::classify::needs_pipeline_classification(&caseload) {
            required_nodes.insert(0, HeuristicNode::Classify);
        }
    }
    let configure_options = resolve_closure_branch_b_options(
        &args.provider,
        args.models.resolve_node_models()?,
        ConfigureScope::closure(required_nodes),
        stored_config,
        env,
    )?;
    let stored_ref = configure_options.stored_config.as_ref();
    let retry_policy = args.transport.resolve_retry_policy(env, stored_ref)?;

    let config_was_present =
        can_fast_forward_existing_config(&configure_options, caseload.config.as_ref());
    caseload.evidence = None;

    let configured = run_branch_b_configure(&configure_options, Some(caseload), telemetry)?;
    let cfg_snapshot = configured.config.clone().unwrap_or_default();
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
    let (docket_opts, admit_opts) =
        build_docket_and_admit_opts(args, env, stored_ref, &cfg_snapshot, thresholds)?;
    let configured = if docket_pre_populated {
        configured
    } else {
        crate::cli::classify::run_lazy_pipeline_classify(
            configured,
            &args.classify,
            env,
            stored_ref,
            docket_opts.timeout,
            snapshot,
            backend,
            active_provider,
            telemetry,
        )?
    };

    execute_configured_admit_spine(
        configured,
        configure_disp,
        docket_pre_populated,
        (&docket_opts, &admit_opts),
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
fn execute_configured_admit_spine(
    configured: Caseload,
    configure_disp: StageDisposition,
    docket_pre_populated: bool,
    stage_opts: (&DocketOptions, &AdmitOptions),
    snapshot: &mut WorkspaceSnapshot,
    backend: &ClosureBackend<'_>,
    active_provider: &dyn StructuredModelProvider,
    telemetry: &TelemetrySession<'_>,
) -> Result<CascadeOutcome, CliError> {
    let (docket_opts, admit_opts) = stage_opts;
    let (after_docket, docket_disp) = if docket_pre_populated {
        (configured, StageDisposition::PrePopulated)
    } else {
        let mut cleared = configured;
        cleared.docket = None;
        let docketed =
            run_docket_stage(docket_opts, cleared, snapshot, active_provider, telemetry)?;
        (docketed, StageDisposition::Executed)
    };

    if after_docket
        .docket
        .as_ref()
        .is_some_and(|d| d.active_docket.is_empty())
    {
        return Ok(CascadeOutcome {
            caseload: after_docket.with_evidence(CaseloadEvidence::default()),
            configure_disp,
            docket_disp,
            admit_disp: StageDisposition::SkippedEmptyDocket,
        });
    }

    crate::cli::hydration::populate_live_target_snapshots(
        &after_docket,
        snapshot,
        backend,
        admit_opts.diff_head_lines,
    );
    let after_admit = run_admit_stage(
        admit_opts,
        after_docket,
        snapshot,
        active_provider,
        telemetry,
    )?;

    Ok(CascadeOutcome {
        caseload: after_admit,
        configure_disp,
        docket_disp,
        admit_disp: StageDisposition::Executed,
    })
}

fn run_docket_stage(
    opts: &DocketOptions,
    caseload: Caseload,
    snapshot: &WorkspaceSnapshot,
    provider: &dyn StructuredModelProvider,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    telemetry
        .run_stage(PipelineStage::Docket, |scope| {
            let instrumented = scope.instrument_provider(provider);
            execute_docket(opts, caseload, snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))
}

fn run_admit_stage(
    opts: &AdmitOptions,
    caseload: Caseload,
    snapshot: &WorkspaceSnapshot,
    provider: &dyn StructuredModelProvider,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    telemetry
        .run_stage(PipelineStage::Admit, |scope| {
            let instrumented = scope.instrument_provider(provider);
            execute_admit(opts, caseload, snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caseload::{
        CaseloadDiscovery, CaseloadDocket, CaseloadIntake, CaseloadValidation, LinkedIssueContext,
    };

    #[test]
    fn test_admit_caseload_override_with_linked_issues_replaces_and_invalidates_upstream() {
        let incoming = Caseload::new()
            .with_intake(CaseloadIntake {
                target_paths: vec!["src/lib.rs".to_string()],
                linked_issues: Some(vec![LinkedIssueContext {
                    number: 383,
                    title: Some("Original issue".to_string()),
                    author: None,
                    labels: Vec::new(),
                    body: None,
                    url: None,
                }]),
                ..CaseloadIntake::default()
            })
            .with_discovery(CaseloadDiscovery::default())
            .with_validation(CaseloadValidation::default())
            .with_docket(CaseloadDocket::default())
            .with_evidence(CaseloadEvidence::default());

        let intake_opts = IntakeOptions {
            linked_issues: Some(vec![LinkedIssueContext {
                number: 391,
                title: Some("Override issue".to_string()),
                author: None,
                labels: Vec::new(),
                body: None,
                url: None,
            }]),
            ..IntakeOptions::default()
        };

        let (updated, disp, intake_changed) =
            resolve_admit_intake(&intake_opts, Some(incoming), &TelemetrySession::noop())
                .expect("merge linked_issues onto incoming admit caseload");

        assert_eq!(disp, StageDisposition::Executed);
        assert!(intake_changed);
        assert!(updated.discovery.is_none());
        assert!(updated.validation.is_none());
        assert!(updated.docket.is_none());
        assert!(updated.evidence.is_none());
        let intake = updated.intake.expect("intake");
        assert_eq!(intake.target_paths, vec!["src/lib.rs".to_string()]);
        let issues = intake.linked_issues.expect("linked_issues");
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].number, 391);
    }
}
