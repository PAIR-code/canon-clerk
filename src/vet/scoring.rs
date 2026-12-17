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
    file_construct_present_question_key, file_exception_question_key,
    file_exception_satisfied_question_key, file_question_key, span_exception_question_key,
    span_question_key,
};
use super::slices::VettingExhibitSlice;
use crate::caseload::{ContestedSpan, ExhibitVettingScores, VettingStatus};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ClearanceReason {
    ConstructAbsent,
    DirectCompliance,
    VerifiedException { clause_index: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CaseClearanceProvenance {
    DirectCompliance,
    ConstructAbsent,
    VerifiedException { clause_index: usize },
    MixedPaths,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct UnitScores {
    pub(super) direct: f64,
    pub(super) exception_claim: f64,
    pub(super) construct_present: f64,
    pub(super) exception_satisfied: Option<(usize, f64)>,
}

pub(super) struct CaseSummaryInput<'a> {
    pub(super) status: VettingStatus,
    pub(super) provenance: Option<CaseClearanceProvenance>,
    pub(super) resolved_model: &'a str,
    pub(super) min_direct: f64,
    pub(super) max_exception: f64,
    pub(super) max_construct_present: f64,
    pub(super) min_exception_satisfied: Option<f64>,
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
    pub(super) clearance: Option<ClearanceReason>,
    pub(super) model: String,
    pub(super) exhibit_scores: BTreeMap<String, ExhibitVettingScores>,
    pub(super) contested_files: Vec<String>,
    pub(super) contested_spans: Vec<ContestedSpan>,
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
    None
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
    let unit = UnitScores {
        direct,
        exception_claim,
        construct_present,
        exception_satisfied,
    };
    let persisted = ExhibitVettingScores {
        vetting_score: direct,
        exception_claim_score: Some(exception_claim),
        construct_present_score: Some(construct_present),
        exception_satisfied_score: exception_satisfied.map(|(_, s)| s),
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
    params: &DiscriminativeVetParams<'_>,
    model: String,
) -> SliceEvaluation {
    let mut min_score = whole.direct;
    let mut max_exception_score = whole.exception_claim;
    let mut max_construct_present_score = whole.construct_present;
    let mut exhibit_scores = BTreeMap::new();
    let mut contested_files = Vec::new();
    let mut contested_spans = Vec::new();

    for file_path in &slice.file_paths {
        let (file_unit, persisted) = extract_file_scores(file_path, whole, scores, exception_count);
        let file_score = file_unit.direct;
        let file_exception_score = file_unit.exception_claim;
        let file_construct_present_score = file_unit.construct_present;
        let file_exception_satisfied = file_unit.exception_satisfied;
        exhibit_scores.insert(file_path.clone(), persisted);

        min_score = min_score.min(file_score);
        max_exception_score = max_exception_score.max(file_exception_score);
        max_construct_present_score = max_construct_present_score.max(file_construct_present_score);

        let file_cleared_by_absence_or_exception = file_construct_present_score
            < params.construct_present_threshold
            || file_exception_satisfied
                .is_some_and(|(_, s)| s >= params.exception_satisfied_threshold);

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
            if !file_cleared_by_absence_or_exception {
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

        if file_cleared_by_absence_or_exception {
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

    let whole_clearance = evaluate_unit_clearance(whole, params);
    let slice_clearance = if contested_files.is_empty() {
        whole_clearance
    } else {
        None
    };

    if slice_clearance.is_none() && contested_files.is_empty() {
        contested_files.extend(slice.file_paths.iter().cloned());
    }

    SliceEvaluation {
        min_score,
        max_exception_score,
        max_construct_present_score,
        exception_satisfied_score: whole.exception_satisfied.map(|(_, s)| s),
        clearance: slice_clearance,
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
                    "Prima facie compliant via discriminative vetting{slice_note} (`{model}`: direct {direct:.3} >= {:.2}, exception {exc:.3} < {:.2}, construct_present {present:.3}{exc_sat_note}).",
                    params.threshold, params.exception_threshold
                ),
                CaseClearanceProvenance::ConstructAbsent => format!(
                    "Prima facie compliant (governed construct absent) via discriminative vetting{slice_note} (`{model}`: construct_present {present:.3} < {:.2}, direct {direct:.3}, exception {exc:.3}{exc_sat_note}).",
                    params.construct_present_threshold
                ),
                CaseClearanceProvenance::VerifiedException { clause_index } => {
                    let clause_num = clause_index + 1;
                    let exc_sat = input.min_exception_satisfied.unwrap_or(0.0);
                    format!(
                        "Prima facie compliant (Exception #{clause_num} satisfied) via discriminative vetting{slice_note} (`{model}`: exception_satisfied {exc_sat:.3} >= {:.2}, direct {direct:.3}, exception {exc:.3}, construct_present {present:.3}).",
                        params.exception_satisfied_threshold
                    )
                }
                CaseClearanceProvenance::MixedPaths => format!(
                    "Prima facie compliant (multi-path slice clearance) via discriminative vetting{slice_note} (`{model}`: direct {direct:.3}, exception {exc:.3}, construct_present {present:.3}{exc_sat_note})."
                ),
            }
        }
        VettingStatus::Contested => format!(
            "Contested via discriminative vetting{slice_note}{span_note} (`{model}`: direct {direct:.3} vs {:.2}, exception {exc:.3} vs {:.2}, construct_present {present:.3} vs {:.2}{exc_sat_note}); bound over for substantive `audit`.",
            params.threshold, params.exception_threshold, params.construct_present_threshold
        ),
    }
}
