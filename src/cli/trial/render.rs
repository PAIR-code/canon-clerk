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

//! Terminal output renderers (`stylish`, `compact`, `json`) for `canon-clerk trial`.

use super::TrialFormat;
use crate::caseload::{
    CanonTrialAssessment, Caseload, HeuristicNode, TrialDisposition, TrialThresholdBand,
};
use crate::cli::CliError;
use crate::cli::adjudication_provenance::{
    write_dismiss_provenance, write_trial_provenance, write_vet_provenance,
};
use crate::cli::args::SortOrder;
use crate::cli::provenance::{
    StageDisposition, write_admit_provenance, write_closure_configure_provenance,
    write_discover_provenance, write_docket_provenance, write_filing_intake_provenance,
    write_validate_provenance,
};
use std::io::Write;

/// Per-stage provenance watermarks and effective thresholds for rendering `canon-clerk trial`.
#[derive(Debug, Clone, Copy)]
pub(super) struct TrialWatermarks {
    pub(super) intake: StageDisposition,
    pub(super) discover: StageDisposition,
    pub(super) validate: StageDisposition,
    pub(super) configure: StageDisposition,
    pub(super) docket: StageDisposition,
    pub(super) admit: StageDisposition,
    pub(super) dismiss: StageDisposition,
    pub(super) vet: StageDisposition,
    pub(super) trial: StageDisposition,
    pub(super) total_workspace_canons: Option<usize>,
    pub(super) docket_threshold: f64,
    pub(super) admit_threshold: f64,
    pub(super) vet_threshold: f64,
    pub(super) trial_thresholds: TrialThresholdBand,
}

pub(super) fn render_trial_output(
    caseload: &Caseload,
    watermarks: TrialWatermarks,
    format: TrialFormat,
    sort: SortOrder,
    verbose: bool,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    match format {
        TrialFormat::Json => {
            serde_json::to_writer_pretty(&mut *stdout, caseload).map_err(|err| {
                CliError::runtime(format!("Failed to serialize Caseload JSON: {err}"))
            })?;
            writeln!(stdout).map_err(|err| CliError::runtime(err.to_string()))?;
            Ok(())
        }
        TrialFormat::Compact => render_trial_compact(caseload, sort, stdout)
            .map_err(|err| CliError::runtime(err.to_string())),
        TrialFormat::Stylish => render_trial_stylish(caseload, watermarks, sort, verbose, stdout)
            .map_err(|err| CliError::runtime(err.to_string())),
    }
}

fn sorted_trial_entries(
    caseload: &Caseload,
    sort: SortOrder,
) -> Vec<(&String, &CanonTrialAssessment)> {
    let Some(trial) = caseload.trial.as_ref() else {
        return Vec::new();
    };
    let mut entries: Vec<(&String, &CanonTrialAssessment)> = trial.cases.iter().collect();
    match sort {
        SortOrder::Canon => {}
        SortOrder::ScoreAsc => {
            entries.sort_by(|(k1, a1), (k2, a2)| {
                let s1 = a1.violates_score.unwrap_or(0.0);
                let s2 = a2.violates_score.unwrap_or(0.0);
                s1.total_cmp(&s2).then_with(|| k1.cmp(k2))
            });
        }
        SortOrder::ScoreDesc => {
            entries.sort_by(|(k1, a1), (k2, a2)| {
                let s1 = a1.violates_score.unwrap_or(0.0);
                let s2 = a2.violates_score.unwrap_or(0.0);
                s2.total_cmp(&s1).then_with(|| k1.cmp(k2))
            });
        }
    }
    entries
}

fn format_anchors_compact(assessment: &CanonTrialAssessment) -> String {
    if assessment.anchors.is_empty() {
        return "-".to_string();
    }
    assessment
        .anchors
        .iter()
        .map(|a| format!("{}:L{}..L{}", a.path, a.start_line, a.end_line))
        .collect::<Vec<_>>()
        .join(",")
}

fn render_trial_compact(
    caseload: &Caseload,
    sort: SortOrder,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    for (canon, assessment) in sorted_trial_entries(caseload, sort) {
        if assessment.disposition == TrialDisposition::Cleared {
            continue;
        }
        let v_str = assessment
            .violates_score
            .map_or_else(|| "-".to_string(), |v| format!("{v:.2}"));
        let c_str = assessment
            .compliant_score
            .map_or_else(|| "-".to_string(), |c| format!("{c:.2}"));
        let anchors = format_anchors_compact(assessment);
        let summary = assessment.trial_summary.replace(['\t', '\n', '\r'], " ");
        writeln!(
            stdout,
            "{canon}\t{}\t{v_str}\t{c_str}\t{anchors}\t{summary}",
            assessment.disposition.as_str()
        )?;
    }
    Ok(())
}

fn render_trial_stylish(
    caseload: &Caseload,
    w: TrialWatermarks,
    sort: SortOrder,
    verbose: bool,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    writeln!(stdout, "Pipeline Provenance:")?;
    write_filing_intake_provenance(caseload.intake.as_ref(), w.intake, stdout)?;
    write_discover_provenance(
        caseload.discovery.as_ref(),
        w.discover,
        w.total_workspace_canons,
        stdout,
    )?;
    write_validate_provenance(caseload.validation.as_ref(), w.validate, stdout)?;
    write_closure_configure_provenance(
        caseload,
        &[
            HeuristicNode::Docket,
            HeuristicNode::Admit,
            HeuristicNode::Dismiss,
            HeuristicNode::Vet,
            HeuristicNode::Trial,
        ],
        w.configure,
        stdout,
    )?;
    write_docket_provenance(
        caseload.docket.as_ref(),
        w.docket,
        w.docket_threshold,
        stdout,
    )?;
    write_admit_provenance(
        caseload.evidence.as_ref(),
        w.admit,
        w.admit_threshold,
        stdout,
    )?;
    write_dismiss_provenance(caseload.dismissal.as_ref(), w.dismiss, stdout)?;
    write_vet_provenance(
        caseload.vetting.as_ref(),
        caseload.evidence.as_ref(),
        w.vet,
        w.vet_threshold,
        stdout,
    )?;
    write_trial_provenance(caseload.trial.as_ref(), w.trial, w.trial_thresholds, stdout)?;

    let (cleared, failed, escalated) = caseload.trial.as_ref().map_or((0, 0, 0), |t| {
        (
            t.cleared_cases.len(),
            t.failed_cases.len(),
            t.escalated_cases.len(),
        )
    });

    writeln!(stdout)?;
    if failed == 0 && escalated == 0 {
        writeln!(
            stdout,
            "Trial Gate: PASS ({cleared} cleared, 0 failed, 0 escalated)"
        )?;
    } else {
        writeln!(
            stdout,
            "Trial Gate: ACTION REQUIRED ({cleared} cleared, {failed} failed, {escalated} escalated)"
        )?;
    }

    for (canon, assessment) in sorted_trial_entries(caseload, sort) {
        if assessment.disposition == TrialDisposition::Cleared && !verbose {
            continue;
        }
        writeln!(
            stdout,
            "  [{}] {} — {}",
            assessment.disposition.as_str(),
            canon,
            assessment.trial_summary
        )?;
        for anchor in &assessment.anchors {
            writeln!(
                stdout,
                "      -> {}:L{}..L{} (violates={:.2})",
                anchor.path, anchor.start_line, anchor.end_line, anchor.violation_score
            )?;
        }
    }

    Ok(())
}
