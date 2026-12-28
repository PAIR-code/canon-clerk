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

//! Single-stage execution helpers for the `audit` cascade spine.

use super::finalize::fold_vetted_to_verdict;
use super::stages::AuditCascadeOutcome;
use crate::admit::{AdmitOptions, execute_admit};
use crate::audit::{AuditOptions, execute_audit};
use crate::caseload::{Caseload, CaseloadDismissal, CaseloadVerdict, CaseloadVetting};
use crate::cli::CliError;
use crate::cli::closure::ClosureBackend;
use crate::cli::hydration::populate_live_target_snapshots;
use crate::cli::provenance::StageDisposition;
use crate::discover::WorkspaceSnapshot;
use crate::dismiss::{DismissOptions, execute_dismiss};
use crate::docket::{DocketOptions, execute_docket};
use crate::provider::StructuredModelProvider;
use crate::telemetry::{PipelineStage, TelemetrySession};
use crate::vet::{VetOptions, execute_vet};

pub(super) fn execute_docket_step(
    configured: Caseload,
    skip_docket: bool,
    docket_opts: &DocketOptions,
    snapshot: &WorkspaceSnapshot,
    provider: &dyn StructuredModelProvider,
    telemetry: &TelemetrySession<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if skip_docket {
        let disp = if configured.docket.is_some() {
            StageDisposition::PrePopulated
        } else {
            StageDisposition::SkippedZeroEvidence
        };
        return Ok((configured, disp));
    }
    let mut cleared = configured;
    cleared.docket = None;
    cleared.evidence = None;
    cleared.dismissal = None;
    cleared.vetting = None;
    let docketed = telemetry
        .run_stage(PipelineStage::Docket, |scope| {
            let instrumented = scope.instrument_provider(provider);
            execute_docket(docket_opts, cleared, snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))?;
    Ok((docketed, StageDisposition::Executed))
}

#[allow(
    clippy::too_many_arguments,
    reason = "Single-stage admit step runner threading options, workspace snapshot, backend, provider, and telemetry"
)]
pub(super) fn execute_admit_step(
    after_docket: Caseload,
    evidence_pre: bool,
    admit_opts: &AdmitOptions,
    snapshot: &mut WorkspaceSnapshot,
    backend: &ClosureBackend<'_>,
    provider: &dyn StructuredModelProvider,
    telemetry: &TelemetrySession<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if evidence_pre {
        return Ok((after_docket, StageDisposition::PrePopulated));
    }
    let mut cleared = after_docket;
    cleared.evidence = None;
    cleared.dismissal = None;
    cleared.vetting = None;
    populate_live_target_snapshots(&cleared, snapshot, backend, admit_opts.diff_head_lines);
    let admitted = telemetry
        .run_stage(PipelineStage::Admit, |scope| {
            let instrumented = scope.instrument_provider(provider);
            execute_admit(admit_opts, cleared, snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))?;
    Ok((admitted, StageDisposition::Executed))
}

pub(super) fn execute_dismiss_step(
    after_admit: Caseload,
    skip_dismiss: bool,
    dismiss_opts: &DismissOptions,
    snapshot: &WorkspaceSnapshot,
    provider: &dyn StructuredModelProvider,
    telemetry: &TelemetrySession<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if skip_dismiss {
        let disp = if after_admit.dismissal.is_some() {
            StageDisposition::PrePopulated
        } else {
            StageDisposition::SkippedAbsentVetting
        };
        return Ok((after_admit, disp));
    }
    let mut cleared = after_admit;
    cleared.dismissal = None;
    cleared.vetting = None;
    let dismissed = telemetry
        .run_stage(PipelineStage::Dismiss, |scope| {
            let instrumented = scope.instrument_provider(provider);
            execute_dismiss(dismiss_opts, cleared, snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))?;
    Ok((dismissed, StageDisposition::Executed))
}

pub(super) fn execute_vet_step(
    after_dismiss: Caseload,
    vetting_pre_populated: bool,
    vet_opts: &VetOptions,
    snapshot: &WorkspaceSnapshot,
    provider: &dyn StructuredModelProvider,
    telemetry: &TelemetrySession<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if vetting_pre_populated {
        return Ok((after_dismiss, StageDisposition::PrePopulated));
    }
    let mut cleared = after_dismiss;
    cleared.vetting = None;
    let vetted = telemetry
        .run_stage(PipelineStage::Vet, |scope| {
            let instrumented = scope.instrument_provider(provider);
            execute_vet(vet_opts, cleared, snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))?;
    Ok((vetted, StageDisposition::Executed))
}

#[allow(
    clippy::too_many_arguments,
    reason = "Tail of audit cascade running vet and audit after dismiss"
)]
pub(super) fn execute_vet_and_audit_tail(
    after_dismiss: Caseload,
    configure_disp: StageDisposition,
    docket_disp: StageDisposition,
    admit_disp: StageDisposition,
    dismiss_disp: StageDisposition,
    vetting_pre: bool,
    vet_opts: &VetOptions,
    audit_opts: &AuditOptions,
    snapshot: &WorkspaceSnapshot,
    provider: &dyn StructuredModelProvider,
    telemetry: &TelemetrySession<'_>,
) -> Result<AuditCascadeOutcome, CliError> {
    if after_dismiss
        .dismissal
        .as_ref()
        .is_some_and(CaseloadDismissal::is_all_dismissed)
    {
        return Ok(AuditCascadeOutcome {
            caseload: after_dismiss
                .with_vetting(CaseloadVetting::default())
                .with_verdict(CaseloadVerdict::default().with_threshold(audit_opts.threshold)),
            configure_disp,
            docket_disp,
            admit_disp,
            dismiss_disp,
            vet_disp: StageDisposition::SkippedAllDismissed,
            audit_disp: StageDisposition::SkippedAllDismissed,
        });
    }

    let (after_vet, vet_disp) = if !vetting_pre
        && after_dismiss
            .dismissal
            .as_ref()
            .is_some_and(|dm| dm.retained_cases.is_empty())
    {
        (
            after_dismiss.with_vetting(CaseloadVetting::default()),
            StageDisposition::SkippedNoRetainedCases,
        )
    } else {
        execute_vet_step(
            after_dismiss,
            vetting_pre,
            vet_opts,
            snapshot,
            provider,
            telemetry,
        )?
    };

    let has_escalated = after_vet
        .dismissal
        .as_ref()
        .is_some_and(|dm| !dm.escalated_cases.is_empty());
    if !has_escalated
        && let Some(vetting) = after_vet.vetting.as_ref()
        && vetting.is_all_vetted()
    {
        let verdict = fold_vetted_to_verdict(vetting, audit_opts.threshold);
        return Ok(AuditCascadeOutcome {
            caseload: after_vet.with_verdict(verdict),
            configure_disp,
            docket_disp,
            admit_disp,
            dismiss_disp,
            vet_disp,
            audit_disp: StageDisposition::SkippedAllVetted,
        });
    }

    let after_audit = telemetry
        .run_stage(PipelineStage::Audit, |scope| {
            let instrumented = scope.instrument_provider(provider);
            execute_audit(audit_opts, after_vet, snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))?;

    Ok(AuditCascadeOutcome {
        caseload: after_audit,
        configure_disp,
        docket_disp,
        admit_disp,
        dismiss_disp,
        vet_disp,
        audit_disp: StageDisposition::Executed,
    })
}
