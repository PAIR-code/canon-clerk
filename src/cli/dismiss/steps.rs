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

//! Single-stage execution helpers for `canon-clerk dismiss`.

use crate::admit::{AdmitOptions, execute_admit};
use crate::caseload::Caseload;
use crate::cli::CliError;
use crate::cli::closure::ClosureBackend;
use crate::cli::hydration::populate_live_target_snapshots;
use crate::cli::provenance::StageDisposition;
use crate::discover::WorkspaceSnapshot;
use crate::docket::{DocketOptions, execute_docket};
use crate::provider::StructuredModelProvider;
use crate::telemetry::{PipelineStage, TelemetrySession};

pub(super) fn run_dismiss_docket_step(
    mut caseload: Caseload,
    skip: bool,
    docket_opts: &DocketOptions,
    snapshot: &WorkspaceSnapshot,
    provider: &dyn StructuredModelProvider,
    telemetry: &TelemetrySession<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if skip {
        return Ok((caseload, StageDisposition::PrePopulated));
    }
    caseload.docket = None;
    caseload.evidence = None;
    let docketed = telemetry
        .run_stage(PipelineStage::Docket, |scope| {
            execute_docket(
                docket_opts,
                caseload,
                snapshot,
                &scope.instrument_provider(provider),
            )
        })
        .map_err(|err| CliError::usage(err.to_string()))?;
    Ok((docketed, StageDisposition::Executed))
}

pub(super) fn run_dismiss_admit_step(
    mut caseload: Caseload,
    admit_opts: &AdmitOptions,
    snapshot: &mut WorkspaceSnapshot,
    backend: &ClosureBackend<'_>,
    provider: &dyn StructuredModelProvider,
    telemetry: &TelemetrySession<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    caseload.evidence = None;
    populate_live_target_snapshots(&caseload, snapshot, backend, admit_opts.diff_head_lines);
    let admitted = telemetry
        .run_stage(PipelineStage::Admit, |scope| {
            execute_admit(
                admit_opts,
                caseload,
                snapshot,
                &scope.instrument_provider(provider),
            )
        })
        .map_err(|err| CliError::usage(err.to_string()))?;
    Ok((admitted, StageDisposition::Executed))
}
