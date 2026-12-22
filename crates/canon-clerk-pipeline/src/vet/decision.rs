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

//! Discriminative `Noul` prima facie compliance vetting and span localization for `vet`
//! (`google:gemini-decision-*`, `typesafe:jev-*`, `docs/architecture/nodes/vet.md` §4.3).

use super::prompts::{
    COMPLIANCE_QUESTION_KEY, CONSTRUCT_PRESENT_QUESTION_KEY, EXCEPTION_QUESTION_KEY,
    build_slice_noul_items, exception_satisfied_question_key,
};
use super::scoring::{
    CaseSummaryInput, SliceEvaluation, UnitScores, apply_hierarchical_fallback,
    best_exception_satisfied, combine_clearance_provenance, format_vetting_summary,
};
use super::slices::{DiscriminativeCasePlan, VettingExhibitSlice};
use super::{PreparedVettingCase, VetError};
use crate::caseload::{
    CanonVettingAssessment, ExhibitVettingScores, VettingStatus, canonicalize_contested_spans,
    normalize_vetting_score,
};
use crate::concurrency::execute_bounded_stage_work;
use crate::provider::{
    DecisionBudgetProfile, DecisionRequest, ProviderError, StructuredModelProvider,
    is_decision_context_limit_error, partition_decision_items,
};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

const QUESTION_RESERVE_CHARS: usize = 6_144;

pub(super) fn max_discriminative_state_chars_for_profile(profile: DecisionBudgetProfile) -> usize {
    profile
        .max_batch_chars
        .saturating_sub(QUESTION_RESERVE_CHARS)
}

pub(super) fn slice_fits_single_batch(
    slice: &VettingExhibitSlice,
    exceptions: &[String],
    profile: DecisionBudgetProfile,
) -> bool {
    let items = build_slice_noul_items(slice, exceptions);
    partition_decision_items(
        &items,
        slice.state.len(),
        profile.max_nouls_per_call,
        profile.max_batch_chars,
        |(_, q)| q.len(),
    )
    .len()
        <= 1
}

pub(super) struct DiscriminativeVetParams<'a> {
    pub(super) vet_model: &'a str,
    pub(super) threshold: f64,
    pub(super) exception_threshold: f64,
    pub(super) construct_present_threshold: f64,
    pub(super) exception_satisfied_threshold: f64,
    pub(super) concurrency_limit: usize,
    pub(super) timeout: Duration,
}

pub(super) fn execute_discriminative_vetting(
    prepared_cases: &[PreparedVettingCase],
    params: &DiscriminativeVetParams<'_>,
    provider: &dyn StructuredModelProvider,
) -> Result<BTreeMap<String, CanonVettingAssessment>, VetError> {
    let evaluated = execute_bounded_stage_work(
        prepared_cases,
        params.concurrency_limit,
        provider,
        |_idx, case| {
            let assessment = evaluate_single_decision_case(case, params, provider)?;
            let label = format!(
                "{} ({})",
                case.canon_ref,
                assessment.vetting_status.as_str()
            );
            Ok::<_, VetError>(((case.canon_ref.clone(), assessment), label))
        },
    )?;

    Ok(evaluated.into_iter().collect())
}

fn merge_exhibit_scores(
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
            })
            .or_insert(scores);
    }
}

fn oversized_contest_assessment() -> CanonVettingAssessment {
    CanonVettingAssessment {
        vetting_summary:
            "Admitted exhibits exceed discriminative context window; bound over for long-context generative `audit`."
                .to_string(),
        vetting_score: 0.0,
        exception_claim_score: None,
        construct_present_score: None,
        exception_satisfied_score: None,
        vetting_status: VettingStatus::Contested,
        exhibit_scores: BTreeMap::new(),
        contested_exhibits: Vec::new(),
        contested_spans: Vec::new(),
    }
}

fn evaluate_single_decision_case(
    case: &PreparedVettingCase,
    params: &DiscriminativeVetParams<'_>,
    provider: &dyn StructuredModelProvider,
) -> Result<CanonVettingAssessment, VetError> {
    let DiscriminativeCasePlan::Slices(ref slices) = case.discriminative_plan else {
        return Ok(oversized_contest_assessment());
    };
    if slices.is_empty() {
        return Ok(oversized_contest_assessment());
    }

    let mut min_score = 1.0_f64;
    let mut max_exception_score = 0.0_f64;
    let mut max_construct_present_score = 0.0_f64;
    let mut min_exception_satisfied_score: Option<f64> = None;
    let mut resolved_model = params.vet_model.to_string();
    let mut contested_slices = 0usize;
    let mut slice_clearances = Vec::with_capacity(slices.len());
    let mut all_sliceable_paths = BTreeSet::new();
    let mut exhibit_scores: BTreeMap<String, ExhibitVettingScores> = BTreeMap::new();
    let mut contested_file_paths = BTreeSet::new();
    let mut contested_spans = Vec::new();

    for slice in slices {
        for path in &slice.file_paths {
            all_sliceable_paths.insert(path.clone());
        }
        match evaluate_slice(slice, &case.canon_ref, &case.exceptions, params, provider)? {
            SliceOutcome::Scored(scored) => {
                min_score = min_score.min(scored.min_score);
                max_exception_score = max_exception_score.max(scored.max_exception_score);
                max_construct_present_score =
                    max_construct_present_score.max(scored.max_construct_present_score);
                if let Some(exc_sat) = scored.exception_satisfied_score {
                    min_exception_satisfied_score = Some(
                        min_exception_satisfied_score.map_or(exc_sat, |prev| prev.min(exc_sat)),
                    );
                }
                resolved_model = scored.model;
                if let Some(reason) = scored.clearance {
                    slice_clearances.push(reason);
                } else {
                    contested_slices += 1;
                }
                merge_exhibit_scores(&mut exhibit_scores, scored.exhibit_scores);
                contested_file_paths.extend(scored.contested_files);
                contested_spans.extend(scored.contested_spans);
            }
            SliceOutcome::OversizedContest => return Ok(oversized_contest_assessment()),
        }
    }

    let status = if contested_slices == 0 {
        VettingStatus::Vetted
    } else {
        VettingStatus::Contested
    };
    let contested_exhibits = if status == VettingStatus::Contested
        && !contested_file_paths.is_empty()
        && contested_file_paths.len() < all_sliceable_paths.len()
    {
        contested_file_paths.into_iter().collect()
    } else {
        Vec::new()
    };

    if status == VettingStatus::Vetted {
        contested_spans.clear();
    } else {
        canonicalize_contested_spans(&mut contested_spans);
    }

    let provenance =
        (status == VettingStatus::Vetted).then(|| combine_clearance_provenance(&slice_clearances));

    let summary = format_vetting_summary(
        &CaseSummaryInput {
            status,
            provenance,
            resolved_model: &resolved_model,
            min_direct: min_score,
            max_exception: max_exception_score,
            max_construct_present: max_construct_present_score,
            min_exception_satisfied: min_exception_satisfied_score,
            total_slices: slices.len(),
            contested_slices,
            contested_exhibits: &contested_exhibits,
            contested_spans: &contested_spans,
        },
        params,
    );

    Ok(CanonVettingAssessment {
        vetting_summary: summary,
        vetting_score: min_score,
        exception_claim_score: Some(max_exception_score),
        construct_present_score: Some(max_construct_present_score),
        exception_satisfied_score: min_exception_satisfied_score,
        vetting_status: status,
        exhibit_scores,
        contested_exhibits,
        contested_spans,
    })
}

enum SliceOutcome {
    Scored(SliceEvaluation),
    OversizedContest,
}

fn evaluate_slice(
    slice: &VettingExhibitSlice,
    canon_ref: &str,
    exceptions: &[String],
    params: &DiscriminativeVetParams<'_>,
    provider: &dyn StructuredModelProvider,
) -> Result<SliceOutcome, VetError> {
    let profile = DecisionBudgetProfile::for_model(params.vet_model);
    let items = build_slice_noul_items(slice, exceptions);
    let batches = partition_decision_items(
        &items,
        slice.state.len(),
        profile.max_nouls_per_call,
        profile.max_batch_chars,
        |(_, q)| q.len(),
    );

    let mut all_scores = BTreeMap::new();
    let mut resolved_model = params.vet_model.to_string();

    for batch in batches {
        let questions: BTreeMap<String, String> = batch.into_iter().collect();
        let decision_req = DecisionRequest {
            model_specifier: params.vet_model.to_string(),
            state: slice.state.clone(),
            questions,
            timeout: params.timeout,
            call_label: Some(canon_ref.to_string()),
        };

        let decision_resp = match provider.evaluate_decisions(&decision_req) {
            Ok(resp) => resp,
            Err(ProviderError::HttpStatus {
                status_code: 400,
                ref detail,
                ..
            }) if is_decision_context_limit_error(detail) => {
                return Ok(SliceOutcome::OversizedContest);
            }
            Err(err) => return Err(VetError::Provider(err)),
        };

        resolved_model = decision_resp.resolved_model;
        for (key, raw_score) in decision_resp.scores {
            let normalized = normalize_vetting_score(raw_score).map_err(|detail| {
                VetError::Provider(ProviderError::SchemaDecode {
                    model_specifier: params.vet_model.to_string(),
                    message: format!(
                        "invalid compliance `noul` score `{key}` for `{canon_ref}`: {detail}"
                    ),
                })
            })?;
            all_scores.insert(key, normalized);
        }
    }

    let whole = extract_whole_slice_scores(&all_scores, exceptions.len(), canon_ref, params)?;

    Ok(SliceOutcome::Scored(apply_hierarchical_fallback(
        slice,
        exceptions.len(),
        whole,
        &all_scores,
        params,
        resolved_model,
    )))
}

fn extract_whole_slice_scores(
    all_scores: &BTreeMap<String, f64>,
    exception_count: usize,
    canon_ref: &str,
    params: &DiscriminativeVetParams<'_>,
) -> Result<UnitScores, VetError> {
    let missing = |desc: &str| {
        VetError::Provider(ProviderError::SchemaDecode {
            model_specifier: params.vet_model.to_string(),
            message: format!("missing {desc} `noul` score for active case `{canon_ref}`"),
        })
    };
    let direct = all_scores
        .get(COMPLIANCE_QUESTION_KEY)
        .copied()
        .ok_or_else(|| missing("compliance"))?;
    let exception_claim = all_scores
        .get(EXCEPTION_QUESTION_KEY)
        .copied()
        .ok_or_else(|| missing("exception-claim"))?;
    let construct_present = all_scores
        .get(CONSTRUCT_PRESENT_QUESTION_KEY)
        .copied()
        .ok_or_else(|| missing("governed-construct-present"))?;

    for idx in 0..exception_count {
        let key = exception_satisfied_question_key(idx);
        if !all_scores.contains_key(&key) {
            return Err(missing(&format!("exception-satisfied `{key}`")));
        }
    }

    Ok(UnitScores {
        direct,
        exception_claim,
        construct_present,
        exception_satisfied: best_exception_satisfied(
            all_scores,
            exception_count,
            exception_satisfied_question_key,
        ),
    })
}
