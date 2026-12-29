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

//! Output finalization and short-circuit exit helpers for `canon-clerk vet`.

use super::VetArgs;
use super::render::{VetWatermarks, render_vet_output};
use super::stages::VetCascadeThresholds;
use crate::caseload::{
    Caseload, CaseloadDismissal, CaseloadDocket, CaseloadEvidence, CaseloadVetting,
};
use crate::cli::CliError;
use crate::cli::provenance::StageDisposition;
use std::collections::BTreeMap;
use std::io::Write;

pub(super) fn finalize_vetting_and_exit_code(
    args: &VetArgs,
    caseload: Caseload,
    wm: &VetWatermarks,
    env: &BTreeMap<String, String>,
    stdout: &mut dyn Write,
) -> Result<Caseload, CliError> {
    args.io.write_output_caseload(&caseload)?;
    render_vet_output(args, &caseload, wm, env, stdout)?;
    let has_escalated = caseload
        .dismissal
        .as_ref()
        .is_some_and(|d| !d.escalated_cases.is_empty());
    let has_contested = caseload
        .vetting
        .as_ref()
        .is_some_and(|v| !v.is_all_vetted());
    if has_escalated || has_contested {
        return Err(CliError::silent(1));
    }
    Ok(caseload)
}

pub(super) fn finish_zero_candidate_vet(
    args: &VetArgs,
    caseload: Caseload,
    intake_disp: StageDisposition,
    total_workspace_canons: Option<usize>,
    thresholds: VetCascadeThresholds,
    env: &BTreeMap<String, String>,
    stdout: &mut dyn Write,
) -> Result<Caseload, CliError> {
    let enriched = caseload
        .with_docket(CaseloadDocket::default())
        .with_evidence(CaseloadEvidence::default())
        .with_dismissal(CaseloadDismissal::default())
        .with_vetting(CaseloadVetting::default());
    let wm = VetWatermarks {
        intake: intake_disp,
        discover: StageDisposition::ZeroCandidateShortCircuit,
        validate: StageDisposition::SkippedZeroCandidates,
        configure: StageDisposition::SkippedZeroCandidates,
        docket: StageDisposition::SkippedZeroCandidates,
        admit: StageDisposition::SkippedZeroCandidates,
        dismiss: StageDisposition::SkippedZeroCandidates,
        vet: StageDisposition::SkippedZeroCandidates,
        total_workspace_canons,
        docket_threshold: thresholds.docket_threshold,
        admit_threshold: thresholds.admit_threshold,
        vet_threshold: thresholds.vet_threshold,
    };
    finalize_vetting_and_exit_code(args, enriched, &wm, env, stdout)
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal CLI helper formatting validation failure provenance watermarks across the vet closure"
)]
pub(super) fn handle_validation_failure(
    args: &VetArgs,
    caseload: &Caseload,
    intake_disp: StageDisposition,
    discover_disp: StageDisposition,
    total_workspace_canons: Option<usize>,
    thresholds: VetCascadeThresholds,
    env: &BTreeMap<String, String>,
    stdout: &mut dyn Write,
) -> Result<Caseload, CliError> {
    args.io.write_output_caseload(caseload)?;
    let wm = VetWatermarks {
        intake: intake_disp,
        discover: discover_disp,
        validate: StageDisposition::ValidationFailed,
        configure: StageDisposition::SkippedValidationFailed,
        docket: StageDisposition::SkippedValidationFailed,
        admit: StageDisposition::SkippedValidationFailed,
        dismiss: StageDisposition::SkippedValidationFailed,
        vet: StageDisposition::SkippedValidationFailed,
        total_workspace_canons,
        docket_threshold: thresholds.docket_threshold,
        admit_threshold: thresholds.admit_threshold,
        vet_threshold: thresholds.vet_threshold,
    };
    render_vet_output(args, caseload, &wm, env, stdout)?;
    Err(CliError::silent(1))
}
