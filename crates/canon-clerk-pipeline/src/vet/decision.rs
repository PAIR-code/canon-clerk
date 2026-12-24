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
    COMPLIANCE_QUESTION_KEY, CONSTRUCT_PRESENT_QUESTION_KEY, DIFF_TRIGGERED_QUESTION_KEY,
    EVIDENCE_SUFFICIENT_QUESTION_KEY, EXCEPTION_QUESTION_KEY, SliceNoulOptions,
    build_slice_noul_items, exception_satisfied_question_key,
};
use super::revet::{InitialCaseAccumulator, merge_exhibit_scores, run_enriched_revet};
use super::scoring::{
    InitialSliceRoute, SliceEvaluation, UnitScores, apply_hierarchical_fallback,
    best_exception_satisfied, combine_clearance_provenance,
};
use super::slices::{DiscriminativeCasePlan, VettingExhibitSlice};
use super::summary::{CaseSummaryInput, format_vetting_summary};
use super::{PreparedVettingCase, VetError};
use crate::caseload::{
    CanonVettingAssessment, CaseloadDiscovery, CaseloadIntake, ExhibitVettingScores, VettingStatus,
    canonicalize_contested_spans, normalize_vetting_score,
};
use crate::concurrency::execute_bounded_stage_work;
use crate::discover::WorkspaceSnapshot;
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
    noul_options: SliceNoulOptions,
    profile: DecisionBudgetProfile,
) -> bool {
    let items = build_slice_noul_items(slice, exceptions, noul_options);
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
    pub(super) diff_triggered_threshold: f64,
    pub(super) evidence_sufficient_threshold: f64,
    pub(super) concurrency_limit: usize,
    pub(super) timeout: Duration,
    pub(super) intake: &'a CaseloadIntake,
    pub(super) discovery: &'a CaseloadDiscovery,
    pub(super) workspace: &'a WorkspaceSnapshot,
}

pub(super) fn execute_discriminative_vetting(
    prepared_cases: &[PreparedVettingCase<'_>],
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

fn oversized_contest_assessment() -> CanonVettingAssessment {
    CanonVettingAssessment {
        vetting_summary:
            "Admitted exhibits exceed discriminative context window; bound over for long-context generative `audit`."
                .to_string(),
        vetting_score: 0.0,
        exception_claim_score: None,
        construct_present_score: None,
        exception_satisfied_score: None,
        diff_triggered_score: None,
        evidence_sufficient_score: None,
        revet_outcome: None,
        vetting_status: VettingStatus::Contested,
        exhibit_scores: BTreeMap::new(),
        contested_exhibits: Vec::new(),
        contested_spans: Vec::new(),
    }
}

struct InitialRunResult {
    acc: InitialCaseAccumulator,
    min_evidence_sufficient_score: Option<f64>,
    contested_slices: usize,
    any_promoted_to_revet: bool,
}

fn evaluate_initial_slices(
    case: &PreparedVettingCase<'_>,
    slices: &[VettingExhibitSlice],
    is_diff_filing: bool,
    params: &DiscriminativeVetParams<'_>,
    provider: &dyn StructuredModelProvider,
) -> Result<Option<InitialRunResult>, VetError> {
    let revet_can_add_context = is_diff_filing || slices.len() > 1;
    let initial_noul_options = SliceNoulOptions {
        is_diff_filing,
        include_evidence_sufficient: true,
    };

    let mut min_score = 1.0_f64;
    let mut max_exception_score = 0.0_f64;
    let mut max_construct_present_score = 0.0_f64;
    let mut min_exception_satisfied_score: Option<f64> = None;
    let mut max_diff_triggered_score: Option<f64> = None;
    let mut min_evidence_sufficient_score: Option<f64> = None;
    let mut resolved_model = params.vet_model.to_string();
    let mut contested_slices = 0usize;
    let mut slice_clearances = Vec::with_capacity(slices.len());
    let mut any_promoted_to_revet = false;
    let mut promoted_slice_files = BTreeSet::new();
    let mut all_sliceable_paths = BTreeSet::new();
    let mut exhibit_scores: BTreeMap<String, ExhibitVettingScores> = BTreeMap::new();
    let mut contested_file_paths = BTreeSet::new();
    let mut contested_spans = Vec::new();

    for slice in slices {
        for path in &slice.file_paths {
            all_sliceable_paths.insert(path.clone());
        }
        match evaluate_slice(
            slice,
            &case.canon_ref,
            &case.canon.exceptions,
            initial_noul_options,
            revet_can_add_context,
            params,
            provider,
        )? {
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
                if let Some(diff_trig) = scored.max_diff_triggered_score {
                    max_diff_triggered_score = Some(
                        max_diff_triggered_score.map_or(diff_trig, |prev| prev.max(diff_trig)),
                    );
                }
                if let Some(ev_suff) = scored.evidence_sufficient_score {
                    min_evidence_sufficient_score = Some(
                        min_evidence_sufficient_score.map_or(ev_suff, |prev| prev.min(ev_suff)),
                    );
                }
                resolved_model = scored.model;
                match scored.initial_route {
                    InitialSliceRoute::Vetted(reason) => slice_clearances.push(reason),
                    InitialSliceRoute::PromoteToRevet => {
                        any_promoted_to_revet = true;
                        contested_slices += 1;
                        promoted_slice_files.extend(slice.file_paths.iter().cloned());
                    }
                    InitialSliceRoute::Contested => {
                        contested_slices += 1;
                    }
                }
                merge_exhibit_scores(&mut exhibit_scores, scored.exhibit_scores);
                contested_file_paths.extend(scored.contested_files);
                contested_spans.extend(scored.contested_spans);
            }
            SliceOutcome::OversizedContest => return Ok(None),
        }
    }

    Ok(Some(InitialRunResult {
        acc: InitialCaseAccumulator {
            min_score,
            max_exception_score,
            max_construct_present_score,
            min_exception_satisfied_score,
            max_diff_triggered_score,
            resolved_model,
            slice_clearances,
            exhibit_scores,
            contested_file_paths,
            contested_spans,
            promoted_slice_files,
            all_sliceable_paths,
            status: if contested_slices == 0 {
                VettingStatus::Vetted
            } else {
                VettingStatus::Contested
            },
        },
        min_evidence_sufficient_score,
        contested_slices,
        any_promoted_to_revet,
    }))
}

fn evaluate_single_decision_case(
    case: &PreparedVettingCase<'_>,
    params: &DiscriminativeVetParams<'_>,
    provider: &dyn StructuredModelProvider,
) -> Result<CanonVettingAssessment, VetError> {
    let DiscriminativeCasePlan::Slices(ref slices) = case.discriminative_plan else {
        return Ok(oversized_contest_assessment());
    };
    if slices.is_empty() {
        return Ok(oversized_contest_assessment());
    }

    let is_diff_filing = !params.intake.diffs.is_empty();
    let Some(InitialRunResult {
        mut acc,
        min_evidence_sufficient_score,
        contested_slices,
        any_promoted_to_revet,
    }) = evaluate_initial_slices(case, slices, is_diff_filing, params, provider)?
    else {
        return Ok(oversized_contest_assessment());
    };
    let revet_outcome = if any_promoted_to_revet && !acc.all_sliceable_paths.is_empty() {
        Some(run_enriched_revet(
            case,
            is_diff_filing,
            &mut acc,
            params,
            provider,
        )?)
    } else {
        None
    };

    let status = acc.status;
    let contested_exhibits = if status == VettingStatus::Contested
        && !acc.contested_file_paths.is_empty()
        && acc.contested_file_paths.len() < acc.all_sliceable_paths.len()
    {
        acc.contested_file_paths.into_iter().collect()
    } else {
        Vec::new()
    };

    if status == VettingStatus::Vetted {
        acc.contested_spans.clear();
    } else {
        canonicalize_contested_spans(&mut acc.contested_spans);
    }

    let provenance = (status == VettingStatus::Vetted)
        .then(|| combine_clearance_provenance(&acc.slice_clearances));

    let summary = format_vetting_summary(
        &CaseSummaryInput {
            status,
            provenance,
            revet_outcome,
            resolved_model: &acc.resolved_model,
            min_direct: acc.min_score,
            max_exception: acc.max_exception_score,
            max_construct_present: acc.max_construct_present_score,
            min_exception_satisfied: acc.min_exception_satisfied_score,
            max_diff_triggered: acc.max_diff_triggered_score,
            min_evidence_sufficient: min_evidence_sufficient_score,
            total_slices: slices.len(),
            contested_slices,
            contested_exhibits: &contested_exhibits,
            contested_spans: &acc.contested_spans,
        },
        params,
    );

    Ok(CanonVettingAssessment {
        vetting_summary: summary,
        vetting_score: acc.min_score,
        exception_claim_score: Some(acc.max_exception_score),
        construct_present_score: Some(acc.max_construct_present_score),
        exception_satisfied_score: acc.min_exception_satisfied_score,
        diff_triggered_score: acc.max_diff_triggered_score,
        evidence_sufficient_score: min_evidence_sufficient_score,
        revet_outcome,
        vetting_status: status,
        exhibit_scores: acc.exhibit_scores,
        contested_exhibits,
        contested_spans: acc.contested_spans,
    })
}

pub(super) enum SliceOutcome {
    Scored(SliceEvaluation),
    OversizedContest,
}

pub(super) fn evaluate_slice(
    slice: &VettingExhibitSlice,
    canon_ref: &str,
    exceptions: &[String],
    noul_options: SliceNoulOptions,
    revet_can_add_context: bool,
    params: &DiscriminativeVetParams<'_>,
    provider: &dyn StructuredModelProvider,
) -> Result<SliceOutcome, VetError> {
    let profile = DecisionBudgetProfile::for_model(params.vet_model);
    let items = build_slice_noul_items(slice, exceptions, noul_options);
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

    let whole = extract_whole_slice_scores(
        &all_scores,
        exceptions.len(),
        noul_options,
        canon_ref,
        params,
    )?;

    Ok(SliceOutcome::Scored(apply_hierarchical_fallback(
        slice,
        exceptions.len(),
        whole,
        &all_scores,
        revet_can_add_context,
        params,
        resolved_model,
    )))
}

fn extract_whole_slice_scores(
    all_scores: &BTreeMap<String, f64>,
    exception_count: usize,
    noul_options: SliceNoulOptions,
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

    let diff_triggered = if noul_options.is_diff_filing {
        Some(
            all_scores
                .get(DIFF_TRIGGERED_QUESTION_KEY)
                .copied()
                .ok_or_else(|| missing("diff-triggered"))?,
        )
    } else {
        None
    };

    let evidence_sufficient = if noul_options.include_evidence_sufficient {
        Some(
            all_scores
                .get(EVIDENCE_SUFFICIENT_QUESTION_KEY)
                .copied()
                .ok_or_else(|| missing("evidence-sufficient"))?,
        )
    } else {
        None
    };

    Ok(UnitScores {
        direct,
        exception_claim,
        construct_present,
        exception_satisfied: best_exception_satisfied(
            all_scores,
            exception_count,
            exception_satisfied_question_key,
        ),
        diff_triggered,
        evidence_sufficient,
    })
}
