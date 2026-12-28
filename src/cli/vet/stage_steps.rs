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

//! Single-stage execution helpers for the `vet` cascade spine.

use crate::admit::{AdmitOptions, execute_admit};
use crate::caseload::Caseload;
use crate::cli::CliError;
use crate::cli::closure::ClosureBackend;
use crate::cli::hydration::populate_live_target_snapshots;
use crate::cli::provenance::StageDisposition;
use crate::discover::WorkspaceSnapshot;
use crate::dismiss::{DismissOptions, execute_dismiss};
use crate::docket::{DocketOptions, execute_docket};
use crate::provider::StructuredModelProvider;
use crate::telemetry::{PipelineStage, TelemetrySession};

pub(super) fn execute_vet_docket_step(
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
    reason = "Single-stage admit step runner for vet cascade"
)]
pub(super) fn execute_vet_admit_step(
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
    populate_live_target_snapshots(&cleared, snapshot, backend, admit_opts.diff_head_lines);
    let admitted = telemetry
        .run_stage(PipelineStage::Admit, |scope| {
            let instrumented = scope.instrument_provider(provider);
            execute_admit(admit_opts, cleared, snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))?;
    Ok((admitted, StageDisposition::Executed))
}

pub(super) fn execute_vet_dismiss_step(
    after_admit: Caseload,
    dismissal_pre: bool,
    dismiss_opts: &DismissOptions,
    snapshot: &WorkspaceSnapshot,
    provider: &dyn StructuredModelProvider,
    telemetry: &TelemetrySession<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if dismissal_pre {
        return Ok((after_admit, StageDisposition::PrePopulated));
    }
    let mut cleared = after_admit;
    cleared.dismissal = None;
    let dismissed = telemetry
        .run_stage(PipelineStage::Dismiss, |scope| {
            let instrumented = scope.instrument_provider(provider);
            execute_dismiss(dismiss_opts, cleared, snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))?;
    Ok((dismissed, StageDisposition::Executed))
}
