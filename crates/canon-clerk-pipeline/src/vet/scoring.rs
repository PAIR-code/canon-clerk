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

//! Pure merits clearance algebra and hierarchical fail-safe localization fallback for `vet`
//! (`docs/architecture/nodes/vet.md` §4.3).

use super::decision::DiscriminativeVetParams;
use super::prompts::{file_question_key, span_question_key};
use super::slices::VettingExhibitSlice;
use crate::caseload::{ContestedSpan, ExhibitVettingScores};
use std::collections::BTreeMap;

/// Exhaustive initial-slice routing decision (`docs/architecture/nodes/vet.md` §4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InitialSliceRoute {
    Vetted,
    PromoteToRevet,
    Contested,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct UnitScores {
    pub(super) direct: f64,
    pub(super) evidence_sufficient: Option<f64>,
}

pub(super) struct SliceEvaluation {
    pub(super) min_score: f64,
    pub(super) evidence_sufficient_score: Option<f64>,
    pub(super) cleared: bool,
    pub(super) initial_route: InitialSliceRoute,
    pub(super) model: String,
    pub(super) exhibit_scores: BTreeMap<String, ExhibitVettingScores>,
    pub(super) contested_files: Vec<String>,
    pub(super) contested_spans: Vec<ContestedSpan>,
}

fn route_initial_slice(
    whole: UnitScores,
    contested_files_empty: bool,
    revet_can_add_context: bool,
    params: &DiscriminativeVetParams<'_>,
) -> InitialSliceRoute {
    if revet_can_add_context
        && whole
            .evidence_sufficient
            .is_some_and(|ev| ev < params.evidence_sufficient_threshold)
    {
        return InitialSliceRoute::PromoteToRevet;
    }
    if contested_files_empty && whole.direct >= params.threshold {
        return InitialSliceRoute::Vetted;
    }
    InitialSliceRoute::Contested
}

/// Applies conservative merits aggregation and the 3-tier fail-safe localization fallback:
/// 1. File has hot span(s) (`span_direct < threshold`) -> record spans in `contested_spans` and file in `contested_files`.
/// 2. File is contested (`file_direct < threshold`) with 0 hot spans -> retain full file in `contested_files`.
/// 3. Whole slice is contested with 0 contested files/spans -> retain full slice in `contested_files`.
pub(super) fn apply_hierarchical_fallback(
    slice: &VettingExhibitSlice,
    whole: UnitScores,
    scores: &BTreeMap<String, f64>,
    revet_can_add_context: bool,
    params: &DiscriminativeVetParams<'_>,
    model: String,
) -> SliceEvaluation {
    let mut min_score = whole.direct;
    let mut exhibit_scores = BTreeMap::new();
    let mut contested_files = Vec::new();
    let mut contested_spans = Vec::new();

    for file_path in &slice.file_paths {
        let file_score = scores
            .get(&file_question_key(file_path))
            .copied()
            .unwrap_or(whole.direct);
        exhibit_scores.insert(
            file_path.clone(),
            ExhibitVettingScores {
                vetting_score: file_score,
            },
        );
        min_score = min_score.min(file_score);

        let mut hot_spans_for_file = Vec::new();
        for span in slice.spans.iter().filter(|s| s.file_path == *file_path) {
            let span_score = scores.get(&span_question_key(&span.span_id)).copied();
            if let Some(direct) = span_score {
                min_score = min_score.min(direct);
                if direct < params.threshold {
                    hot_spans_for_file.push(ContestedSpan {
                        path: span.file_path.clone(),
                        start_line: span.start_line,
                        end_line: span.end_line,
                        score: direct,
                    });
                }
            }
        }

        if !hot_spans_for_file.is_empty() {
            contested_files.push(file_path.clone());
            contested_spans.extend(hot_spans_for_file);
        } else if file_score < params.threshold {
            contested_files.push(file_path.clone());
        }
    }

    let initial_route = route_initial_slice(
        whole,
        contested_files.is_empty(),
        revet_can_add_context,
        params,
    );
    let cleared = initial_route == InitialSliceRoute::Vetted;

    if !cleared && contested_files.is_empty() {
        contested_files.extend(slice.file_paths.iter().cloned());
    }

    SliceEvaluation {
        min_score,
        evidence_sufficient_score: whole.evidence_sufficient,
        cleared,
        initial_route,
        model,
        exhibit_scores,
        contested_files,
        contested_spans,
    }
}
