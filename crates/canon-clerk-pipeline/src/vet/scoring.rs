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

//! Pure clearance algebra and hierarchical fail-safe localization fallback for `vet`
//! (`docs/architecture/nodes/vet.md` §4.3).

use super::decision::DiscriminativeVetParams;
use super::prompts::{
    file_construct_present_question_key, file_diff_triggered_question_key,
    file_exception_question_key, file_exception_satisfied_question_key, file_question_key,
    span_exception_question_key, span_question_key,
};
use super::slices::VettingExhibitSlice;
use crate::caseload::{ContestedSpan, ExhibitVettingScores};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClearanceReason {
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

impl From<ClearanceReason> for CaseClearanceProvenance {
    fn from(reason: ClearanceReason) -> Self {
        match reason {
            ClearanceReason::DirectCompliance => Self::DirectCompliance,
            ClearanceReason::ConstructAbsent => Self::ConstructAbsent,
            ClearanceReason::VerifiedException { clause_index } => {
                Self::VerifiedException { clause_index }
            }
            ClearanceReason::DiffUnaffected => Self::DiffUnaffected,
        }
    }
}

/// Exhaustive initial-slice routing decision (`docs/architecture/nodes/vet.md` §4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InitialSliceRoute {
    Vetted(CaseClearanceProvenance),
    PromoteToRevet,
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

pub(super) struct SliceEvaluation {
    pub(super) min_score: f64,
    pub(super) max_exception_score: f64,
    pub(super) max_construct_present_score: f64,
    pub(super) exception_satisfied_score: Option<f64>,
    pub(super) max_diff_triggered_score: Option<f64>,
    pub(super) evidence_sufficient_score: Option<f64>,
    pub(super) clearance: Option<CaseClearanceProvenance>,
    pub(super) initial_route: InitialSliceRoute,
    pub(super) model: String,
    pub(super) exhibit_scores: BTreeMap<String, ExhibitVettingScores>,
    pub(super) contested_files: Vec<String>,
    pub(super) contested_spans: Vec<ContestedSpan>,
}

pub(super) fn combine_clearance_provenance(
    provenances: &[CaseClearanceProvenance],
) -> CaseClearanceProvenance {
    let Some(&first) = provenances.first() else {
        return CaseClearanceProvenance::DirectCompliance;
    };
    if first != CaseClearanceProvenance::MixedPaths && provenances.iter().all(|&p| p == first) {
        first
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
    // Conditional positive-existence detector (`diff_triggered`: "Assuming a violation exists, do
    // the +/- diff lines contribute to or trigger it?") uses `< diff_triggered_threshold`
    // to clear untouched pre-existing context on diff filings rather than an inverted
    // double-negative, matching `construct_present` polarity so untouched context falls below
    // the threshold while diff-contributed violations stay above it.
    if unit
        .diff_triggered
        .is_some_and(|score| score < params.diff_triggered_threshold)
    {
        return Some(ClearanceReason::DiffUnaffected);
    }
    None
}

fn route_initial_slice(
    whole: UnitScores,
    contested_files_empty: bool,
    revet_can_add_context: bool,
    params: &DiscriminativeVetParams<'_>,
) -> InitialSliceRoute {
    // Priority 1: ConstructAbsent fast-clear skips enriched re-vetting.
    if contested_files_empty && whole.construct_present < params.construct_present_threshold {
        return InitialSliceRoute::Vetted(CaseClearanceProvenance::ConstructAbsent);
    }
    // Priority 2: Low evidence sufficiency promotes to enriched re-vetting when it can add context.
    if revet_can_add_context
        && whole
            .evidence_sufficient
            .is_some_and(|ev| ev < params.evidence_sufficient_threshold)
    {
        return InitialSliceRoute::PromoteToRevet;
    }
    // Priority 3: Remaining initial-vet clearances (direct, verified exception, or diff-unaffected).
    if contested_files_empty && let Some(reason) = evaluate_unit_clearance(whole, params) {
        return InitialSliceRoute::Vetted(CaseClearanceProvenance::from(reason));
    }
    // Priority 4: Contested (skip enriched re-vetting and bind straight over to `audit`).
    InitialSliceRoute::Contested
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
    revet_can_add_context: bool,
    params: &DiscriminativeVetParams<'_>,
    model: String,
) -> SliceEvaluation {
    let mut bounds = SliceScoreBounds {
        min_score: whole.direct,
        max_exception_score: whole.exception_claim,
    };
    let mut max_construct_present_score = whole.construct_present;
    let mut max_diff_triggered_score = whole.diff_triggered;
    let mut exhibit_scores = BTreeMap::new();
    let mut file_clearances = Vec::with_capacity(slice.file_paths.len());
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
        if let Some(reason) = evaluate_unit_clearance(file_unit, params) {
            file_clearances.push(CaseClearanceProvenance::from(reason));
        }

        bounds.min_score = bounds.min_score.min(file_score);
        bounds.max_exception_score = bounds.max_exception_score.max(file_exception_score);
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

        let hot_spans_for_file = collect_hot_spans_for_file(
            slice,
            file_path,
            file_score,
            file_cleared_by_non_direct,
            scores,
            params,
            &mut bounds,
        );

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

    // Use conservative disjunctive maxima across whole-slice and per-file scores so a hot
    // per-file construct_present or diff_triggered signal cannot be diluted away in multi-file
    // slices when routing the whole slice.
    let conservative_whole = UnitScores {
        construct_present: max_construct_present_score,
        diff_triggered: max_diff_triggered_score,
        ..whole
    };
    let initial_route = match route_initial_slice(
        conservative_whole,
        contested_files.is_empty(),
        revet_can_add_context,
        params,
    ) {
        InitialSliceRoute::Vetted(whole_provenance) => {
            let mut slice_provenances = Vec::with_capacity(1 + file_clearances.len());
            slice_provenances.push(whole_provenance);
            slice_provenances.extend(file_clearances);
            InitialSliceRoute::Vetted(combine_clearance_provenance(&slice_provenances))
        }
        other => other,
    };
    let slice_clearance = match initial_route {
        InitialSliceRoute::Vetted(provenance) => Some(provenance),
        InitialSliceRoute::PromoteToRevet | InitialSliceRoute::Contested => None,
    };

    if slice_clearance.is_none() && contested_files.is_empty() {
        contested_files.extend(slice.file_paths.iter().cloned());
    }

    SliceEvaluation {
        min_score: bounds.min_score,
        max_exception_score: bounds.max_exception_score,
        max_construct_present_score,
        exception_satisfied_score: whole.exception_satisfied.map(|(_, s)| s),
        max_diff_triggered_score,
        evidence_sufficient_score: whole.evidence_sufficient,
        clearance: slice_clearance,
        initial_route,
        model,
        exhibit_scores,
        contested_files,
        contested_spans,
    }
}

struct SliceScoreBounds {
    min_score: f64,
    max_exception_score: f64,
}

fn collect_hot_spans_for_file(
    slice: &VettingExhibitSlice,
    file_path: &str,
    file_score: f64,
    file_cleared_by_non_direct: bool,
    scores: &BTreeMap<String, f64>,
    params: &DiscriminativeVetParams<'_>,
    bounds: &mut SliceScoreBounds,
) -> Vec<ContestedSpan> {
    let mut hot_spans = Vec::new();
    for span in slice.spans.iter().filter(|s| s.file_path == file_path) {
        let span_score = scores.get(&span_question_key(&span.span_id)).copied();
        let span_exception_score = scores
            .get(&span_exception_question_key(&span.span_id))
            .copied();
        if let Some(direct) = span_score {
            bounds.min_score = bounds.min_score.min(direct);
        }
        if let Some(exc) = span_exception_score {
            bounds.max_exception_score = bounds.max_exception_score.max(exc);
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
                hot_spans.push(ContestedSpan {
                    path: span.file_path.clone(),
                    start_line: span.start_line,
                    end_line: span.end_line,
                    score: effective_score,
                });
            }
        }
    }
    hot_spans
}
