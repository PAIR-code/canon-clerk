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

//! Deterministic vetting summary formatting for `vet` (`docs/architecture/nodes/vet.md` §4.3).

use super::decision::DiscriminativeVetParams;
use super::scoring::CaseClearanceProvenance;
use crate::caseload::{ContestedSpan, VettingRevetOutcome, VettingStatus};

pub(super) struct CaseSummaryInput<'a> {
    pub(super) status: VettingStatus,
    pub(super) provenance: Option<CaseClearanceProvenance>,
    pub(super) revet_outcome: Option<VettingRevetOutcome>,
    pub(super) resolved_model: &'a str,
    pub(super) min_direct: f64,
    pub(super) max_exception: f64,
    pub(super) max_construct_present: f64,
    pub(super) min_exception_satisfied: Option<f64>,
    pub(super) max_diff_triggered: Option<f64>,
    pub(super) min_evidence_sufficient: Option<f64>,
    pub(super) total_slices: usize,
    pub(super) contested_slices: usize,
    pub(super) contested_exhibits: &'a [String],
    pub(super) contested_spans: &'a [ContestedSpan],
}

pub(super) fn format_vetting_summary(
    input: &CaseSummaryInput<'_>,
    params: &DiscriminativeVetParams<'_>,
) -> String {
    let slice_note = if input.total_slices > 1 && !input.contested_exhibits.is_empty() {
        format!(
            " across {} slices ({} of {} contested)",
            input.total_slices, input.contested_slices, input.total_slices
        )
    } else if input.total_slices > 1 {
        format!(" across {} slices", input.total_slices)
    } else {
        String::new()
    };
    let span_note = if !input.contested_spans.is_empty() {
        format!(" ({} localized span(s))", input.contested_spans.len())
    } else {
        String::new()
    };
    let exc_sat_note = input
        .min_exception_satisfied
        .map(|s| {
            format!(
                ", exception_satisfied {s:.3} vs {:.2}",
                params.exception_satisfied_threshold
            )
        })
        .unwrap_or_default();
    let diff_trig_note = input
        .max_diff_triggered
        .map(|s| {
            format!(
                ", diff_triggered {s:.3} vs {:.2}",
                params.diff_triggered_threshold
            )
        })
        .unwrap_or_default();
    let ev_suff_note = input
        .min_evidence_sufficient
        .map(|s| {
            format!(
                ", evidence_sufficient {s:.3} vs {:.2}",
                params.evidence_sufficient_threshold
            )
        })
        .unwrap_or_default();
    let revet_note = match input.revet_outcome {
        Some(VettingRevetOutcome::Cleared) => " [enriched re-vet cleared]",
        Some(VettingRevetOutcome::RemainedContested) => " [enriched re-vet contested]",
        Some(VettingRevetOutcome::SkippedBudgetExceeded) => {
            " [enriched re-vet skipped: budget exceeded]"
        }
        None => "",
    };

    let model = input.resolved_model;
    let direct = input.min_direct;
    let exc = input.max_exception;
    let present = input.max_construct_present;

    match input.status {
        VettingStatus::Vetted => {
            match input
                .provenance
                .unwrap_or(CaseClearanceProvenance::DirectCompliance)
            {
                CaseClearanceProvenance::DirectCompliance => format!(
                    "Prima facie compliant via discriminative vetting{slice_note}{revet_note} (`{model}`: direct {direct:.3} >= {:.2}, exception {exc:.3} < {:.2}, construct_present {present:.3}{exc_sat_note}{diff_trig_note}{ev_suff_note}).",
                    params.threshold, params.exception_threshold
                ),
                CaseClearanceProvenance::ConstructAbsent => format!(
                    "Prima facie compliant (governed construct absent) via discriminative vetting{slice_note}{revet_note} (`{model}`: construct_present {present:.3} < {:.2}, direct {direct:.3}, exception {exc:.3}{exc_sat_note}{diff_trig_note}{ev_suff_note}).",
                    params.construct_present_threshold
                ),
                CaseClearanceProvenance::VerifiedException { clause_index } => {
                    let clause_num = clause_index + 1;
                    let exc_sat = input.min_exception_satisfied.unwrap_or(0.0);
                    format!(
                        "Prima facie compliant (Exception #{clause_num} satisfied) via discriminative vetting{slice_note}{revet_note} (`{model}`: exception_satisfied {exc_sat:.3} >= {:.2}, direct {direct:.3}, exception {exc:.3}, construct_present {present:.3}{diff_trig_note}{ev_suff_note}).",
                        params.exception_satisfied_threshold
                    )
                }
                CaseClearanceProvenance::DiffUnaffected => {
                    let diff_trig = input.max_diff_triggered.unwrap_or(0.0);
                    format!(
                        "Prima facie compliant (diff unaffected) via discriminative vetting{slice_note}{revet_note} (`{model}`: diff_triggered {diff_trig:.3} < {:.2}, direct {direct:.3}, exception {exc:.3}, construct_present {present:.3}{exc_sat_note}{ev_suff_note}).",
                        params.diff_triggered_threshold
                    )
                }
                CaseClearanceProvenance::MixedPaths => format!(
                    "Prima facie compliant (multi-path slice clearance) via discriminative vetting{slice_note}{revet_note} (`{model}`: direct {direct:.3}, exception {exc:.3}, construct_present {present:.3}{exc_sat_note}{diff_trig_note}{ev_suff_note})."
                ),
            }
        }
        VettingStatus::Contested => format!(
            "Contested via discriminative vetting{slice_note}{span_note}{revet_note} (`{model}`: direct {direct:.3} vs {:.2}, exception {exc:.3} vs {:.2}, construct_present {present:.3} vs {:.2}{exc_sat_note}{diff_trig_note}{ev_suff_note}); bound over for substantive `audit`.",
            params.threshold, params.exception_threshold, params.construct_present_threshold
        ),
    }
}
