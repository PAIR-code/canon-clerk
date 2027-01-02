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

//! Post-preflight Filing → Environment → Adjudication pipeline adapter for `canon-clerk audit`.

use super::AuditArgs;
use super::finalize::{
    AuditOutputContext, finalize_cascade_result, finish_zero_candidate_audit,
    handle_validation_failure,
};
use super::guards::{
    AuditCascadeThresholds, has_admit_cli_overrides, has_docket_cli_overrides,
    has_vet_cli_overrides,
};
use crate::caseload::Caseload;
use crate::cli::CliError;
use crate::cli::scheduler::adjudication::{
    AdjudicationPlan, AdjudicationTarget, AdmitStageConfig, AuditStageConfig, DismissStageConfig,
    DocketStageConfig, VetStageConfig, run_adjudication_cascade,
};
use crate::cli::scheduler::feeders::{
    CascadeDiscoverRequest, resolve_cascade_discover, resolve_cascade_intake,
    resolve_closure_validate,
};
use crate::cli::scheduler::{SchedulerContext, materialize_closure_snapshot};
use crate::intake::IntakeOptions;
use crate::telemetry::RecordingTelemetrySink;
use std::io::Read;

#[allow(
    clippy::too_many_arguments,
    reason = "Orchestrates post-preflight Filing, Environment, Adjudication, and terminal finalization"
)]
pub(super) fn execute_audit_pipeline(
    args: &AuditArgs,
    stdin: &mut dyn Read,
    ctx: &SchedulerContext<'_>,
    intake_opts: &IntakeOptions,
    incoming: Option<Caseload>,
    thresholds: AuditCascadeThresholds,
    recorded_sink: Option<&RecordingTelemetrySink>,
    output_ctx: &mut AuditOutputContext<'_>,
) -> Result<Caseload, CliError> {
    let intake_res = resolve_cascade_intake("audit", intake_opts, incoming, ctx.telemetry)?;
    let (caseload_after_intake, intake_disp, intake_changed) = (
        intake_res.caseload,
        intake_res.disposition,
        intake_res.intake_changed,
    );

    let (mut snapshot, inline_canons) =
        materialize_closure_snapshot(ctx.backend, &args.canons, stdin, &caseload_after_intake)?;
    let total_workspace_canons = Some(snapshot.canons.len());

    let (caseload_after_discover, discover_disp) = resolve_cascade_discover(
        &CascadeDiscoverRequest {
            canons: &args.canons,
            inline_canons: &inline_canons,
            snapshot: &snapshot,
            intake_changed,
        },
        caseload_after_intake,
        ctx.telemetry,
    )?;

    let finish_telemetry = |out: &mut AuditOutputContext<'_>| {
        ctx.telemetry.finish_pipeline();
        out.telemetry_events = recorded_sink.map(RecordingTelemetrySink::events);
    };

    if caseload_after_discover
        .discovery
        .as_ref()
        .is_some_and(|d| d.candidate_canons.is_empty())
    {
        finish_telemetry(output_ctx);
        return finish_zero_candidate_audit(
            args,
            caseload_after_discover,
            intake_disp,
            total_workspace_canons,
            thresholds,
            output_ctx,
        );
    }

    let (caseload_after_validate, validate_disp) =
        resolve_closure_validate(caseload_after_discover, &snapshot, ctx.telemetry)?;

    if caseload_after_validate
        .validation
        .as_ref()
        .is_some_and(|v| v.has_errors)
    {
        finish_telemetry(output_ctx);
        return handle_validation_failure(
            args,
            &caseload_after_validate,
            intake_disp,
            discover_disp,
            total_workspace_canons,
            thresholds,
            output_ctx,
        );
    }

    let plan = build_audit_plan(args, thresholds)?;
    let cascade_result =
        run_adjudication_cascade(&plan, caseload_after_validate, &mut snapshot, ctx)?;
    finish_telemetry(output_ctx);

    finalize_cascade_result(
        args,
        cascade_result,
        (intake_disp, discover_disp, validate_disp),
        total_workspace_canons,
        thresholds,
        output_ctx,
    )
}

fn build_audit_plan(
    args: &AuditArgs,
    thresholds: AuditCascadeThresholds,
) -> Result<AdjudicationPlan<'_>, CliError> {
    Ok(AdjudicationPlan {
        target: AdjudicationTarget::Audit,
        provider: &args.provider,
        node_models: args.models.resolve_node_models()?,
        transport: &args.transport,
        diff_context: Some(&args.diff_context),
        classify: &args.classify,
        docket: DocketStageConfig {
            threshold: thresholds.docket_threshold,
            batch_size: args.docket_batch_size,
            concurrency: args.docket_concurrency,
            has_cli_overrides: has_docket_cli_overrides(args),
        },
        admit: Some(AdmitStageConfig {
            threshold: thresholds.admit_threshold,
            concurrency: args.admit_concurrency,
            has_cli_overrides: has_admit_cli_overrides(args),
        }),
        dismiss: Some(DismissStageConfig {
            concurrency: args.dismiss_concurrency,
            has_model_override: args.models.dismiss_model.is_some(),
        }),
        vet: Some(VetStageConfig {
            threshold: thresholds.vet_threshold,
            concurrency: args.vet_concurrency,
            has_cli_overrides: has_vet_cli_overrides(args),
        }),
        trial: Some(crate::cli::scheduler::adjudication::TrialStageConfig {
            thresholds: thresholds.trial_thresholds,
            concurrency: args.trial_concurrency,
            has_cli_overrides: args.trial_clear_threshold.is_some()
                || args.trial_fail_threshold.is_some()
                || args.trial_concurrency.is_some()
                || args.models.trial_model.is_some(),
        }),
        audit: Some(AuditStageConfig {
            threshold: thresholds.audit_threshold,
            concurrency: args.audit_concurrency,
            on_missing_credentials: args.on_missing_credentials,
        }),
    })
}
