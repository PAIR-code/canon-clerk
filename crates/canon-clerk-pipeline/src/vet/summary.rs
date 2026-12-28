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

//! Deterministic vetting summary formatting for merits-only `vet` (`docs/architecture/nodes/vet.md` §4.3).

use super::decision::DiscriminativeVetParams;
use crate::caseload::{ContestedSpan, VettingRevetOutcome, VettingStatus};

pub(super) struct CaseSummaryInput<'a> {
    pub(super) status: VettingStatus,
    pub(super) revet_outcome: Option<VettingRevetOutcome>,
    pub(super) resolved_model: &'a str,
    pub(super) min_direct: f64,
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

    match input.status {
        VettingStatus::Vetted => format!(
            "Prima facie compliant via discriminative vetting{slice_note}{revet_note} (`{model}`: direct {direct:.3} >= {:.2}{ev_suff_note}).",
            params.threshold
        ),
        VettingStatus::Contested => format!(
            "Contested via discriminative vetting{slice_note}{span_note}{revet_note} (`{model}`: direct {direct:.3} vs {:.2}{ev_suff_note}); bound over for substantive `audit`.",
            params.threshold
        ),
    }
}
