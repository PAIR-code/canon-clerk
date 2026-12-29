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

//! Stylish, compact, and JSON output rendering for `canon-clerk dismiss`.

use super::stages::DismissPrefixState;
use super::{DismissArgs, DismissFormat};
use crate::caseload::{
    CanonDismissalAssessment, CaseDismissalDisposition, Caseload, HeuristicNode,
};
use crate::cli::CliError;
use crate::cli::args::SortOrder;
use crate::cli::provenance::{
    StageDisposition, write_admit_provenance, write_closure_configure_provenance,
    write_discover_provenance, write_dismiss_provenance, write_docket_provenance,
    write_filing_intake_provenance, write_validate_provenance,
};
use crate::telemetry::TelemetrySession;
use std::cmp::Ordering;
use std::io::Write;

pub(super) struct DismissWatermarks {
    pub(super) intake: StageDisposition,
    pub(super) discover: StageDisposition,
    pub(super) validate: StageDisposition,
    pub(super) configure: StageDisposition,
    pub(super) docket: StageDisposition,
    pub(super) admit: StageDisposition,
    pub(super) dismiss: StageDisposition,
    pub(super) total_workspace_canons: Option<usize>,
    pub(super) docket_threshold: f64,
    pub(super) admit_threshold: f64,
}

pub(super) fn make_watermarks(
    prefix: &DismissPrefixState,
    configure: StageDisposition,
    docket: StageDisposition,
    admit: StageDisposition,
    dismiss: StageDisposition,
) -> DismissWatermarks {
    DismissWatermarks {
        intake: prefix.intake,
        discover: prefix.discover,
        validate: prefix.validate,
        configure,
        docket,
        admit,
        dismiss,
        total_workspace_canons: prefix.total_workspace_canons,
        docket_threshold: prefix.docket_threshold,
        admit_threshold: prefix.admit_threshold,
    }
}

pub(super) fn finish_dismiss_short_circuit(
    args: &DismissArgs,
    caseload: &Caseload,
    prefix: DismissPrefixState,
    tail_disp: StageDisposition,
    stdout: &mut dyn Write,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    telemetry.finish_pipeline();
    emit_dismiss_output(
        args,
        caseload,
        make_watermarks(&prefix, tail_disp, tail_disp, tail_disp, tail_disp),
        stdout,
    )
}

pub(super) fn emit_dismiss_output(
    args: &DismissArgs,
    caseload: &Caseload,
    wm: DismissWatermarks,
    stdout: &mut dyn Write,
) -> Result<Caseload, CliError> {
    args.caseload.write_output_caseload(caseload)?;

    match args.effective_format() {
        DismissFormat::Json => {
            let encoded = serde_json::to_string_pretty(caseload).map_err(|e| {
                CliError::runtime(format!("Failed to serialize Caseload JSON: {e}"))
            })?;
            writeln!(stdout, "{encoded}")
                .map_err(|e| CliError::runtime(format!("Failed to write stdout: {e}")))?;
        }
        DismissFormat::Compact => {
            if let Some(dm) = caseload.dismissal.as_ref() {
                for (canon_ref, case) in sorted_dismissal_entries(&dm.cases, args.sort) {
                    let reason = case.dismissal_reason.map_or("-", |r| r.as_str());
                    writeln!(
                        stdout,
                        "{canon_ref}\t{}\t{reason}\t{}",
                        case.disposition.as_str(),
                        case.dismissal_summary
                    )
                    .map_err(|e| CliError::runtime(format!("Failed to write stdout: {e}")))?;
                }
            }
        }
        DismissFormat::Stylish => {
            let _ = writeln!(stdout, "Pipeline Provenance:");
            let _ = write_filing_intake_provenance(caseload.intake.as_ref(), wm.intake, stdout);
            let _ = write_discover_provenance(
                caseload.discovery.as_ref(),
                wm.discover,
                wm.total_workspace_canons,
                stdout,
            );
            let _ = write_validate_provenance(caseload.validation.as_ref(), wm.validate, stdout);
            let _ = write_closure_configure_provenance(
                caseload,
                &[
                    HeuristicNode::Docket,
                    HeuristicNode::Admit,
                    HeuristicNode::Dismiss,
                ],
                wm.configure,
                stdout,
            );
            let _ = write_docket_provenance(
                caseload.docket.as_ref(),
                wm.docket,
                wm.docket_threshold,
                stdout,
            );
            let _ = write_admit_provenance(
                caseload.evidence.as_ref(),
                wm.admit,
                wm.admit_threshold,
                stdout,
            );
            let _ = write_dismiss_provenance(caseload.dismissal.as_ref(), wm.dismiss, stdout);
            if let Some(dm) = caseload.dismissal.as_ref() {
                let _ = writeln!(
                    stdout,
                    "\nDismissal Manifest: {} dismissed, {} retained for vet, {} escalated to audit",
                    dm.dismissed_cases.len(),
                    dm.retained_cases.len(),
                    dm.escalated_cases.len()
                );
                for (canon_ref, case) in sorted_dismissal_entries(&dm.cases, args.sort) {
                    if case.disposition != CaseDismissalDisposition::Dismissed {
                        let _ = writeln!(
                            stdout,
                            "  [{}] {}: {}",
                            case.disposition.as_str(),
                            canon_ref,
                            case.dismissal_summary
                        );
                    }
                }
            }
        }
    }
    Ok(caseload.clone())
}

fn sorted_dismissal_entries(
    cases: &std::collections::BTreeMap<String, CanonDismissalAssessment>,
    sort: SortOrder,
) -> Vec<(&String, &CanonDismissalAssessment)> {
    let mut rows: Vec<(&String, &CanonDismissalAssessment)> = cases.iter().collect();
    match sort {
        SortOrder::Canon => rows.sort_by_key(|(a, _)| *a),
        SortOrder::ScoreAsc => rows.sort_by(|(a_ref, a), (b_ref, b)| {
            a.construct_present_score
                .unwrap_or(1.0)
                .total_cmp(&b.construct_present_score.unwrap_or(1.0))
                .then_with(|| a_ref.cmp(b_ref))
        }),
        SortOrder::ScoreDesc => rows.sort_by(|(a_ref, a), (b_ref, b)| {
            b.construct_present_score
                .unwrap_or(1.0)
                .total_cmp(&a.construct_present_score.unwrap_or(1.0))
                .then_with(|| a_ref.cmp(b_ref))
                .then(Ordering::Equal)
        }),
    }
    rows
}
