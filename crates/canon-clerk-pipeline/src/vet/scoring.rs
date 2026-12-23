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

//! Pure 3-way clearance algebra, hierarchical fail-safe localization fallback, and
//! deterministic vetting summary formatting for `vet` (`docs/architecture/nodes/vet.md` §4.3).

use super::decision::DiscriminativeVetParams;
use super::prompts::{
    file_construct_present_question_key, file_diff_triggered_question_key,
    file_exception_question_key, file_exception_satisfied_question_key, file_question_key,
    span_exception_question_key, span_question_key,
};
use super::slices::VettingExhibitSlice;
use crate::caseload::{ContestedSpan, ExhibitVettingScores, VettingRevetOutcome, VettingStatus};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ClearanceReason {
    ConstructAbsent,
    DirectCompliance,
    VerifiedException { clause_index: usize },
    DiffUnaffected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CaseClearanceProvenance {
    DirectCompliance,
    ConstructAbsent,
    VerifiedException { clause_index: usize },
    DiffUnaffected,
    MixedPaths,
}

/// Exhaustive Pass 1 per-slice routing decision (`docs/architecture/nodes/vet.md` §4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pass1SliceRoute {
    Vetted(ClearanceReason),
    PromoteToPass2,
    Contested,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct UnitScores {
    pub(super) direct: f64,
    pub(super) exception_claim: f64,
    pub(super) construct_present: f64,
    pub(super) exception_satisfied: Option<(usize, f64)>,
    pub(super) diff_triggered: Option<f64>,
    pub(super) evidence_sufficient: Option<f64>,
}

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

pub(super) struct SliceEvaluation {
    pub(super) min_score: f64,
    pub(super) max_exception_score: f64,
    pub(super) max_construct_present_score: f64,
    pub(super) exception_satisfied_score: Option<f64>,
    pub(super) max_diff_triggered_score: Option<f64>,
    pub(super) evidence_sufficient_score: Option<f64>,
    pub(super) clearance: Option<ClearanceReason>,
    pub(super) pass1_route: Pass1SliceRoute,
    pub(super) model: String,
    pub(super) exhibit_scores: BTreeMap<String, ExhibitVettingScores>,
    pub(super) contested_files: Vec<String>,
    pub(super) contested_spans: Vec<ContestedSpan>,
}

pub(super) fn merge_exhibit_scores(
    target: &mut BTreeMap<String, ExhibitVettingScores>,
    incoming: BTreeMap<String, ExhibitVettingScores>,
) {
    for (path, scores) in incoming {
        target
            .entry(path)
            .and_modify(|existing| {
                existing.vetting_score = existing.vetting_score.min(scores.vetting_score);
                existing.exception_claim_score =
                    match (existing.exception_claim_score, scores.exception_claim_score) {
                        (Some(a), Some(b)) => Some(a.max(b)),
                        (a, b) => a.or(b),
                    };
                existing.construct_present_score = match (
                    existing.construct_present_score,
                    scores.construct_present_score,
                ) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                };
                existing.exception_satisfied_score = match (
                    existing.exception_satisfied_score,
                    scores.exception_satisfied_score,
                ) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                };
                existing.diff_triggered_score =
                    match (existing.diff_triggered_score, scores.diff_triggered_score) {
                        (Some(a), Some(b)) => Some(a.max(b)),
                        (a, b) => a.or(b),
                    };
            })
            .or_insert(scores);
    }
}

pub(super) fn combine_clearance_provenance(reasons: &[ClearanceReason]) -> CaseClearanceProvenance {
    let Some(&first) = reasons.first() else {
        return CaseClearanceProvenance::DirectCompliance;
    };
    if reasons.iter().all(|&r| r == first) {
        match first {
            ClearanceReason::DirectCompliance => CaseClearanceProvenance::DirectCompliance,
            ClearanceReason::ConstructAbsent => CaseClearanceProvenance::ConstructAbsent,
            ClearanceReason::VerifiedException { clause_index } => {
                CaseClearanceProvenance::VerifiedException { clause_index }
            }
            ClearanceReason::DiffUnaffected => CaseClearanceProvenance::DiffUnaffected,
        }
    } else {
        CaseClearanceProvenance::MixedPaths
    }
}

pub(super) fn best_exception_satisfied(
    scores: &BTreeMap<String, f64>,
    exception_count: usize,
    key_fn: impl Fn(usize) -> String,
) -> Option<(usize, f64)> {
    if exception_count == 0 {
        return None;
    }
    let mut best: Option<(usize, f64)> = None;
    for idx in 0..exception_count {
        if let Some(&score) = scores.get(&key_fn(idx)) {
            match best {
                None => best = Some((idx, score)),
                Some((_, best_score)) if score > best_score => best = Some((idx, score)),
                _ => {}
            }
        }
    }
    best
}

fn evaluate_unit_clearance(
    unit: UnitScores,
    params: &DiscriminativeVetParams<'_>,
) -> Option<ClearanceReason> {
    if unit.construct_present < params.construct_present_threshold {
        return Some(ClearanceReason::ConstructAbsent);
    }
    if unit.direct >= params.threshold && unit.exception_claim < params.exception_threshold {
        return Some(ClearanceReason::DirectCompliance);
    }
    if let Some((clause_index, score)) = unit.exception_satisfied
        && score >= params.exception_satisfied_threshold
    {
        return Some(ClearanceReason::VerifiedException { clause_index });
    }
    // Positive-existence detector (`diff_triggered`) uses `< diff_triggered_threshold` (0.20) to
    // clear untouched pre-existing context on diff filings rather than an inverted double-negative
    // ("is the diff free of new violations?"), matching `construct_present` polarity. Empirical
    // `scripts/bench-consistency.sh --stage vet --trials 5` calibration (`google:gemini-decision-2`,
    // 30 active cases across 187 modified files) separated untouched pre-existing context slices
    // (`0.014..0.038`, max `0.199` across 28 cleared cases) from contested slices (`0.303..0.782`)
    // with 100.0% unanimous agreement (0/30 flaky, max stddev `0.0000`).
    if unit
        .diff_triggered
        .is_some_and(|score| score < params.diff_triggered_threshold)
    {
        return Some(ClearanceReason::DiffUnaffected);
    }
    None
}

fn route_pass1_slice(
    whole: UnitScores,
    contested_files_empty: bool,
    pass2_can_add_context: bool,
    params: &DiscriminativeVetParams<'_>,
) -> Pass1SliceRoute {
    // Priority 1: ConstructAbsent fast-clear skips Pass 2.
    if contested_files_empty && whole.construct_present < params.construct_present_threshold {
        return Pass1SliceRoute::Vetted(ClearanceReason::ConstructAbsent);
    }
    // Priority 2: Low evidence sufficiency promotes to Pass 2 when Pass 2 can add context.
    if pass2_can_add_context
        && whole
            .evidence_sufficient
            .is_some_and(|ev| ev < params.evidence_sufficient_threshold)
    {
        return Pass1SliceRoute::PromoteToPass2;
    }
    // Priority 3: Remaining Pass 1 clearances (direct, verified exception, or diff-unaffected).
    if contested_files_empty && let Some(reason) = evaluate_unit_clearance(whole, params) {
        return Pass1SliceRoute::Vetted(reason);
    }
    // Priority 4: Contested (skip Pass 2 and bind straight over to `audit`).
    Pass1SliceRoute::Contested
}

fn extract_file_scores(
    file_path: &str,
    whole: UnitScores,
    scores: &BTreeMap<String, f64>,
    exception_count: usize,
) -> (UnitScores, ExhibitVettingScores) {
    let direct = scores
        .get(&file_question_key(file_path))
        .copied()
        .unwrap_or(whole.direct);
    let exception_claim = scores
        .get(&file_exception_question_key(file_path))
        .copied()
        .unwrap_or(whole.exception_claim);
    let construct_present = scores
        .get(&file_construct_present_question_key(file_path))
        .copied()
        .unwrap_or(whole.construct_present);
    let exception_satisfied = best_exception_satisfied(scores, exception_count, |idx| {
        file_exception_satisfied_question_key(idx, file_path)
    })
    .or(whole.exception_satisfied);
    let diff_triggered = scores
        .get(&file_diff_triggered_question_key(file_path))
        .copied()
        .or(whole.diff_triggered);
    let unit = UnitScores {
        direct,
        exception_claim,
        construct_present,
        exception_satisfied,
        diff_triggered,
        evidence_sufficient: whole.evidence_sufficient,
    };
    let persisted = ExhibitVettingScores {
        vetting_score: direct,
        exception_claim_score: Some(exception_claim),
        construct_present_score: Some(construct_present),
        exception_satisfied_score: exception_satisfied.map(|(_, s)| s),
        diff_triggered_score: diff_triggered,
    };
    (unit, persisted)
}

/// Applies conservative multi-noul aggregation, per-file/per-slice 3-way clearance, and the
/// 3-tier fail-safe localization fallback:
/// 1. Non-cleared file has hot span(s) (`direct < threshold || exception >= exception_threshold`)
///    -> record spans in `contested_spans` and file in `contested_files`.
/// 2. Non-cleared file is contested (`file_direct < threshold || file_exception >= exception_threshold`)
///    with 0 hot spans -> retain full file in `contested_files` (no span narrowing).
/// 3. Whole slice fails all 3 clearance paths with 0 contested files/spans -> retain full slice
///    in `contested_files`.
pub(super) fn apply_hierarchical_fallback(
    slice: &VettingExhibitSlice,
    exception_count: usize,
    whole: UnitScores,
    scores: &BTreeMap<String, f64>,
    pass2_can_add_context: bool,
    params: &DiscriminativeVetParams<'_>,
    model: String,
) -> SliceEvaluation {
    let mut min_score = whole.direct;
    let mut max_exception_score = whole.exception_claim;
    let mut max_construct_present_score = whole.construct_present;
    let mut max_diff_triggered_score = whole.diff_triggered;
    let mut exhibit_scores = BTreeMap::new();
    let mut contested_files = Vec::new();
    let mut contested_spans = Vec::new();

    for file_path in &slice.file_paths {
        let (file_unit, persisted) = extract_file_scores(file_path, whole, scores, exception_count);
        let file_score = file_unit.direct;
        let file_exception_score = file_unit.exception_claim;
        let file_construct_present_score = file_unit.construct_present;
        let file_exception_satisfied = file_unit.exception_satisfied;
        let file_diff_triggered_score = file_unit.diff_triggered;
        exhibit_scores.insert(file_path.clone(), persisted);

        min_score = min_score.min(file_score);
        max_exception_score = max_exception_score.max(file_exception_score);
        max_construct_present_score = max_construct_present_score.max(file_construct_present_score);
        if let Some(dt) = file_diff_triggered_score {
            max_diff_triggered_score =
                Some(max_diff_triggered_score.map_or(dt, |prev| prev.max(dt)));
        }

        let file_cleared_by_non_direct = file_construct_present_score
            < params.construct_present_threshold
            || file_exception_satisfied
                .is_some_and(|(_, s)| s >= params.exception_satisfied_threshold)
            || file_diff_triggered_score.is_some_and(|d| d < params.diff_triggered_threshold);

        let mut hot_spans_for_file = Vec::new();
        for span in slice.spans.iter().filter(|s| &s.file_path == file_path) {
            let span_score = scores.get(&span_question_key(&span.span_id)).copied();
            let span_exception_score = scores
                .get(&span_exception_question_key(&span.span_id))
                .copied();
            if let Some(direct) = span_score {
                min_score = min_score.min(direct);
            }
            if let Some(exc) = span_exception_score {
                max_exception_score = max_exception_score.max(exc);
            }
            if !file_cleared_by_non_direct {
                let direct_hot = span_score.is_some_and(|s| s < params.threshold);
                let exception_hot =
                    span_exception_score.is_some_and(|e| e >= params.exception_threshold);
                if direct_hot || exception_hot {
                    let effective_direct = span_score.unwrap_or(file_score);
                    let effective_score = if let Some(exc) = span_exception_score {
                        effective_direct.min((1.0 - exc).clamp(0.0, 1.0))
                    } else {
                        effective_direct
                    };
                    hot_spans_for_file.push(ContestedSpan {
                        path: span.file_path.clone(),
                        start_line: span.start_line,
                        end_line: span.end_line,
                        score: effective_score,
                    });
                }
            }
        }

        if file_cleared_by_non_direct {
            continue;
        }

        if !hot_spans_for_file.is_empty() {
            contested_files.push(file_path.clone());
            contested_spans.extend(hot_spans_for_file);
        } else if file_score < params.threshold
            || file_exception_score >= params.exception_threshold
        {
            contested_files.push(file_path.clone());
        }
    }

    let pass1_route = route_pass1_slice(
        whole,
        contested_files.is_empty(),
        pass2_can_add_context,
        params,
    );
    let slice_clearance = match pass1_route {
        Pass1SliceRoute::Vetted(reason) => Some(reason),
        Pass1SliceRoute::PromoteToPass2 | Pass1SliceRoute::Contested => None,
    };

    if slice_clearance.is_none() && contested_files.is_empty() {
        contested_files.extend(slice.file_paths.iter().cloned());
    }

    SliceEvaluation {
        min_score,
        max_exception_score,
        max_construct_present_score,
        exception_satisfied_score: whole.exception_satisfied.map(|(_, s)| s),
        max_diff_triggered_score,
        evidence_sufficient_score: whole.evidence_sufficient,
        clearance: slice_clearance,
        pass1_route,
        model,
        exhibit_scores,
        contested_files,
        contested_spans,
    }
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
        Some(VettingRevetOutcome::Cleared) => " [pass 2 re-vet cleared]",
        Some(VettingRevetOutcome::RemainedContested) => " [pass 2 re-vet contested]",
        Some(VettingRevetOutcome::SkippedBudgetExceeded) => " [pass 2 skipped: budget exceeded]",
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
