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

//! Post-preflight Branch A → Branch B → adjudication pipeline orchestration for `canon-clerk audit`.

use super::AuditArgs;
use super::finalize::{
    AuditOutputContext, finalize_cascade_result, finish_zero_candidate_audit,
    handle_validation_failure,
};
use super::stages::{AuditCascadeThresholds, execute_jit_configure_docket_admit_and_audit};
use crate::caseload::Caseload;
use crate::cli::CliError;
use crate::cli::closure::{
    ClosureBackend, materialize_closure_snapshot, resolve_cascade_discover, resolve_cascade_intake,
    resolve_closure_validate,
};
use crate::configure::StoredConfig;
use crate::intake::IntakeOptions;
use crate::telemetry::{RecordingTelemetrySink, TelemetrySession};
use std::collections::BTreeMap;
use std::io::Read;

#[allow(
    clippy::too_many_arguments,
    reason = "Orchestrates post-preflight Branch A, Branch B, and terminal finalization"
)]
pub(super) fn execute_audit_pipeline(
    args: &AuditArgs,
    stdin: &mut dyn Read,
    env: &BTreeMap<String, String>,
    backend: &ClosureBackend<'_>,
    intake_opts: &IntakeOptions,
    incoming: Option<Caseload>,
    stored_config: Option<StoredConfig>,
    thresholds: AuditCascadeThresholds,
    active_telemetry: &TelemetrySession<'_>,
    recorded_sink: Option<&RecordingTelemetrySink>,
    output_ctx: &mut AuditOutputContext<'_>,
) -> Result<Caseload, CliError> {
    let (caseload_after_intake, intake_disp, intake_changed) =
        resolve_cascade_intake("audit", intake_opts, incoming, active_telemetry)?;

    let (mut snapshot, inline_canons) =
        materialize_closure_snapshot(backend, &args.canons, stdin, &caseload_after_intake)?;
    let total_workspace_canons = Some(snapshot.canons.len());

    let (caseload_after_discover, discover_disp) = resolve_cascade_discover(
        &args.canons,
        &inline_canons,
        caseload_after_intake,
        &snapshot,
        intake_changed,
        active_telemetry,
    )?;

    let finish_telemetry = |ctx: &mut AuditOutputContext<'_>| {
        active_telemetry.finish_pipeline();
        ctx.telemetry_events = recorded_sink.map(RecordingTelemetrySink::events);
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
        resolve_closure_validate(caseload_after_discover, &snapshot, active_telemetry)?;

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

    let cascade_result = execute_jit_configure_docket_admit_and_audit(
        args,
        env,
        stored_config,
        thresholds,
        caseload_after_validate,
        &mut snapshot,
        backend,
        active_telemetry,
    )?;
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
