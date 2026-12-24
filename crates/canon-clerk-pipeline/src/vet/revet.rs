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

//! Selective context-enriched re-vetting for `vet` (`docs/architecture/nodes/vet.md` §4.3).

use super::decision::{DiscriminativeVetParams, SliceOutcome, evaluate_slice};
use super::prompts::SliceNoulOptions;
use super::scoring::CaseClearanceProvenance;
use super::slices::build_enriched_revet_slice;
use super::{PreparedVettingCase, VetError};
use crate::caseload::{ContestedSpan, ExhibitVettingScores, VettingRevetOutcome, VettingStatus};
use crate::provider::{DecisionBudgetProfile, StructuredModelProvider};
use std::collections::{BTreeMap, BTreeSet};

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

/// Mutable case-level initial-vetting accumulator updated in place when selective context-enriched
/// re-vetting runs.
pub(super) struct InitialCaseAccumulator {
    pub(super) min_score: f64,
    pub(super) max_exception_score: f64,
    pub(super) max_construct_present_score: f64,
    pub(super) min_exception_satisfied_score: Option<f64>,
    pub(super) max_diff_triggered_score: Option<f64>,
    pub(super) resolved_model: String,
    pub(super) slice_clearances: Vec<CaseClearanceProvenance>,
    pub(super) exhibit_scores: BTreeMap<String, ExhibitVettingScores>,
    pub(super) contested_file_paths: BTreeSet<String>,
    pub(super) contested_spans: Vec<ContestedSpan>,
    pub(super) promoted_slice_files: BTreeSet<String>,
    pub(super) all_sliceable_paths: BTreeSet<String>,
    pub(super) status: VettingStatus,
}

/// Runs selective full-file context-enriched re-vetting for a promoted case, mutating
/// `acc` in place and returning the resulting [`VettingRevetOutcome`].
pub(super) fn run_enriched_revet(
    case: &PreparedVettingCase<'_>,
    is_diff_filing: bool,
    acc: &mut InitialCaseAccumulator,
    params: &DiscriminativeVetParams<'_>,
    provider: &dyn StructuredModelProvider,
) -> Result<VettingRevetOutcome, VetError> {
    let mut target_files = acc.contested_file_paths.clone();
    target_files.extend(acc.promoted_slice_files.iter().cloned());
    if target_files.is_empty() {
        target_files = acc.all_sliceable_paths.clone();
    }

    let profile = DecisionBudgetProfile::for_model(params.vet_model);
    let Some(enriched_slice) = build_enriched_revet_slice(
        &case.canon_ref,
        case.canon,
        &case.admitted_exhibits,
        &target_files,
        params.intake,
        params.discovery,
        params.workspace,
        profile,
    ) else {
        acc.status = VettingStatus::Contested;
        return Ok(VettingRevetOutcome::SkippedBudgetExceeded);
    };

    let revet_noul_options = SliceNoulOptions {
        is_diff_filing,
        include_evidence_sufficient: false,
    };
    match evaluate_slice(
        &enriched_slice,
        &case.canon_ref,
        &case.canon.exceptions,
        revet_noul_options,
        false,
        params,
        provider,
    )? {
        SliceOutcome::OversizedContest => {
            acc.status = VettingStatus::Contested;
            Ok(VettingRevetOutcome::SkippedBudgetExceeded)
        }
        SliceOutcome::Scored(revet) => {
            acc.min_score = revet.min_score;
            acc.max_exception_score = revet.max_exception_score;
            acc.max_construct_present_score = revet.max_construct_present_score;
            acc.min_exception_satisfied_score = revet.exception_satisfied_score;
            acc.max_diff_triggered_score = revet.max_diff_triggered_score;
            acc.resolved_model = revet.model;
            for (path, scores) in revet.exhibit_scores {
                acc.exhibit_scores.insert(path, scores);
            }
            if let Some(reason) = revet.clearance {
                acc.status = VettingStatus::Vetted;
                acc.slice_clearances.push(reason);
                acc.contested_file_paths.clear();
                acc.contested_spans.clear();
                Ok(VettingRevetOutcome::Cleared)
            } else {
                acc.status = VettingStatus::Contested;
                let revet_contested: BTreeSet<String> = revet.contested_files.into_iter().collect();
                if !revet_contested.is_empty() {
                    acc.contested_file_paths = revet_contested;
                    acc.contested_spans
                        .retain(|span| acc.contested_file_paths.contains(&span.path));
                }
                Ok(VettingRevetOutcome::RemainedContested)
            }
        }
    }
}
