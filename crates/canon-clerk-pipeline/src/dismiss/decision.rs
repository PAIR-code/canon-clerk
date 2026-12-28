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

//! Single-pass fail-closed discriminative execution for `dismiss`
//! (`docs/architecture/nodes/dismiss.md` §4.3).

use super::prompts::build_dismiss_noul_items;
use super::scoring::{
    DismissSliceEvaluation, DismissThresholds, WholeScoreContext, extract_whole_scores,
    score_dismiss_slice,
};
use super::{DismissError, PreparedDismissCase};
use crate::audit::is_metadata_plane_id;
use crate::caseload::{
    CanonDismissalAssessment, CaseDismissalDisposition, CaseloadIntake, DismissalReason,
    ExceptionClauseScores, ExhibitDismissalAssessment, ExhibitDisposition, normalize_vetting_score,
};
use crate::concurrency::execute_bounded_stage_work;
use crate::provider::{
    DecisionBudgetProfile, DecisionRequest, ProviderError, StructuredModelProvider,
    is_decision_context_limit_error, partition_decision_items,
};
use crate::vet::slices::{DiscriminativeCasePlan, VettingExhibitSlice};
use std::collections::BTreeMap;
use std::time::Duration;

pub(super) struct DiscriminativeDismissParams<'a> {
    pub(super) dismiss_model: &'a str,
    pub(super) thresholds: DismissThresholds,
    pub(super) concurrency_limit: usize,
    pub(super) timeout: Duration,
    pub(super) intake: &'a CaseloadIntake,
}

pub(super) fn execute_discriminative_dismissal(
    prepared_cases: &[PreparedDismissCase<'_>],
    params: &DiscriminativeDismissParams<'_>,
    provider: &dyn StructuredModelProvider,
) -> Result<BTreeMap<String, CanonDismissalAssessment>, DismissError> {
    let evaluated = execute_bounded_stage_work(
        prepared_cases,
        params.concurrency_limit,
        provider,
        |_idx, case| {
            let assessment = evaluate_single_case(case, params, provider)?;
            let label = format!("{} ({})", case.canon_ref, assessment.disposition.as_str());
            Ok::<_, DismissError>(((case.canon_ref.clone(), assessment), label))
        },
    )?;

    Ok(evaluated.into_iter().collect())
}

fn oversized_retain_assessment(case: &PreparedDismissCase<'_>) -> CanonDismissalAssessment {
    let retained_exhibits: Vec<String> = case
        .admitted_exhibits
        .iter()
        .map(|e| e.file_path.as_str())
        .filter(|p| !is_metadata_plane_id(p))
        .map(ToString::to_string)
        .collect();
    CanonDismissalAssessment {
        dismissal_summary:
            "Admitted exhibits exceed discriminative context window; retained fail-closed for `vet`."
                .to_string(),
        disposition: CaseDismissalDisposition::Retained,
        dismissal_reason: None,
        matched_exception_clause: None,
        construct_present_score: None,
        diff_triggered_score: None,
        exception_claim_score: None,
        exception_satisfied_score: None,
        exception_clauses: Vec::new(),
        exhibits: BTreeMap::new(),
        dismissed_exhibits: Vec::new(),
        retained_exhibits,
        escalated_exhibits: Vec::new(),
    }
}

enum SliceOutcome {
    Scored(DismissSliceEvaluation),
    OversizedRetain,
}

struct CaseScoreAccumulator {
    exhibits: BTreeMap<String, ExhibitDismissalAssessment>,
    max_construct_present: f64,
    max_diff_triggered: Option<f64>,
    max_exception_claim: f64,
    min_exception_satisfied: Option<f64>,
    agg_clauses: Vec<ExceptionClauseScores>,
    resolved_model: String,
    whole_dispositions: Vec<ExhibitDisposition>,
    whole_reasons: Vec<Option<DismissalReason>>,
    whole_clauses: Vec<Option<usize>>,
}

impl CaseScoreAccumulator {
    fn new(default_model: &str, capacity: usize) -> Self {
        Self {
            exhibits: BTreeMap::new(),
            max_construct_present: 0.0,
            max_diff_triggered: None,
            max_exception_claim: 0.0,
            min_exception_satisfied: None,
            agg_clauses: Vec::new(),
            resolved_model: default_model.to_string(),
            whole_dispositions: Vec::with_capacity(capacity),
            whole_reasons: Vec::with_capacity(capacity),
            whole_clauses: Vec::with_capacity(capacity),
        }
    }

    fn absorb(&mut self, scored: DismissSliceEvaluation) {
        self.resolved_model = scored.model;
        self.max_construct_present = self
            .max_construct_present
            .max(scored.whole.construct_present);
        if let Some(dt) = scored.whole.diff_triggered {
            self.max_diff_triggered = Some(self.max_diff_triggered.map_or(dt, |p| p.max(dt)));
        }
        self.max_exception_claim = self
            .max_exception_claim
            .max(scored.whole.effective_exception_claim());
        if let Some((_, sat)) = scored.whole.best_exception_satisfied() {
            self.min_exception_satisfied =
                Some(self.min_exception_satisfied.map_or(sat, |p| p.min(sat)));
        }
        merge_clause_scores(&mut self.agg_clauses, &scored.whole.clauses);
        self.whole_dispositions.push(scored.whole_disposition);
        self.whole_reasons.push(scored.whole_dismissal_reason);
        self.whole_clauses.push(scored.whole_matched_clause);

        for (path, ex) in scored.exhibits {
            if let Some(cp) = ex.construct_present_score {
                self.max_construct_present = self.max_construct_present.max(cp);
            }
            if let Some(dt) = ex.diff_triggered_score {
                self.max_diff_triggered = Some(self.max_diff_triggered.map_or(dt, |p| p.max(dt)));
            }
            if let Some(ec) = ex.exception_claim_score {
                self.max_exception_claim = self.max_exception_claim.max(ec);
            }
            self.exhibits.insert(path, ex);
        }
    }
}

fn evaluate_single_case(
    case: &PreparedDismissCase<'_>,
    params: &DiscriminativeDismissParams<'_>,
    provider: &dyn StructuredModelProvider,
) -> Result<CanonDismissalAssessment, DismissError> {
    let DiscriminativeCasePlan::Slices(ref slices) = case.discriminative_plan else {
        return Ok(oversized_retain_assessment(case));
    };
    if slices.is_empty() {
        return Ok(oversized_retain_assessment(case));
    }

    let is_diff_filing = !params.intake.diffs.is_empty();
    let exception_count = case.canon.exceptions.len();
    let mut acc = CaseScoreAccumulator::new(params.dismiss_model, slices.len());

    for slice in slices {
        match evaluate_slice(
            slice,
            &case.canon_ref,
            &case.canon.exceptions,
            is_diff_filing,
            params,
            provider,
        )? {
            SliceOutcome::OversizedRetain => return Ok(oversized_retain_assessment(case)),
            SliceOutcome::Scored(scored) => acc.absorb(scored),
        }
    }

    let (dismissed_exhibits, retained_exhibits, escalated_exhibits) =
        partition_exhibit_dispositions(&acc.exhibits);
    let (disposition, dismissal_reason, matched_exception_clause) = resolve_case_disposition(
        &acc.exhibits,
        &retained_exhibits,
        &escalated_exhibits,
        &acc.whole_dispositions,
        &acc.whole_reasons,
        &acc.whole_clauses,
    );

    let dismissal_summary = format_dismissal_summary(&DismissalSummaryInput {
        disposition,
        reason: dismissal_reason,
        matched_clause: matched_exception_clause,
        model: &acc.resolved_model,
        construct_present: acc.max_construct_present,
        diff_triggered: acc.max_diff_triggered,
        exception_claim: acc.max_exception_claim,
        exception_satisfied: acc.min_exception_satisfied,
        dismissed_count: dismissed_exhibits.len(),
        retained_count: retained_exhibits.len(),
        escalated_count: escalated_exhibits.len(),
    });

    let exception_clauses = if exception_count == 0 {
        Vec::new()
    } else {
        acc.agg_clauses
    };

    Ok(CanonDismissalAssessment {
        dismissal_summary,
        disposition,
        dismissal_reason,
        matched_exception_clause,
        construct_present_score: Some(acc.max_construct_present),
        diff_triggered_score: acc.max_diff_triggered,
        exception_claim_score: Some(acc.max_exception_claim),
        exception_satisfied_score: acc.min_exception_satisfied,
        exception_clauses,
        exhibits: acc.exhibits,
        dismissed_exhibits,
        retained_exhibits,
        escalated_exhibits,
    })
}

fn partition_exhibit_dispositions(
    exhibits: &BTreeMap<String, ExhibitDismissalAssessment>,
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut dismissed = Vec::new();
    let mut retained = Vec::new();
    let mut escalated = Vec::new();
    for (path, ex) in exhibits {
        match ex.disposition {
            ExhibitDisposition::Dismissed => dismissed.push(path.clone()),
            ExhibitDisposition::Retained => retained.push(path.clone()),
            ExhibitDisposition::Escalated => escalated.push(path.clone()),
        }
    }
    (dismissed, retained, escalated)
}

fn resolve_case_disposition(
    exhibits: &BTreeMap<String, ExhibitDismissalAssessment>,
    retained_exhibits: &[String],
    escalated_exhibits: &[String],
    whole_dispositions: &[ExhibitDisposition],
    whole_reasons: &[Option<DismissalReason>],
    whole_clauses: &[Option<usize>],
) -> (
    CaseDismissalDisposition,
    Option<DismissalReason>,
    Option<usize>,
) {
    if exhibits.is_empty() {
        if whole_dispositions
            .iter()
            .all(|&d| d == ExhibitDisposition::Dismissed)
        {
            let reason = whole_reasons.first().copied().flatten();
            let clause = whole_clauses.first().copied().flatten();
            return (CaseDismissalDisposition::Dismissed, reason, clause);
        }
        if whole_dispositions.contains(&ExhibitDisposition::Escalated)
            && !whole_dispositions.contains(&ExhibitDisposition::Retained)
        {
            return (CaseDismissalDisposition::Escalated, None, None);
        }
        return (CaseDismissalDisposition::Retained, None, None);
    }

    if retained_exhibits.is_empty() && escalated_exhibits.is_empty() {
        let primary_reason = exhibits.values().find_map(|ex| ex.dismissal_reason);
        let primary_clause = if primary_reason == Some(DismissalReason::SanctionedException) {
            exhibits.values().find_map(|ex| ex.matched_exception_clause)
        } else {
            None
        };
        return (
            CaseDismissalDisposition::Dismissed,
            primary_reason,
            primary_clause,
        );
    }
    if retained_exhibits.is_empty() {
        return (CaseDismissalDisposition::Escalated, None, None);
    }
    (CaseDismissalDisposition::Retained, None, None)
}

fn merge_clause_scores(
    target: &mut Vec<ExceptionClauseScores>,
    incoming: &[ExceptionClauseScores],
) {
    if target.is_empty() {
        target.extend(incoming.iter().cloned());
        return;
    }
    for (dst, src) in target.iter_mut().zip(incoming.iter()) {
        dst.claimed_score = dst.claimed_score.max(src.claimed_score);
        dst.satisfied_score = dst.satisfied_score.min(src.satisfied_score);
    }
}

struct DismissalSummaryInput<'a> {
    disposition: CaseDismissalDisposition,
    reason: Option<DismissalReason>,
    matched_clause: Option<usize>,
    model: &'a str,
    construct_present: f64,
    diff_triggered: Option<f64>,
    exception_claim: f64,
    exception_satisfied: Option<f64>,
    dismissed_count: usize,
    retained_count: usize,
    escalated_count: usize,
}

fn format_dismissal_summary(input: &DismissalSummaryInput<'_>) -> String {
    let model = input.model;
    let construct_present = input.construct_present;
    let exception_claim = input.exception_claim;
    let dismissed_count = input.dismissed_count;
    let retained_count = input.retained_count;
    let escalated_count = input.escalated_count;
    let diff_note = input
        .diff_triggered
        .map(|s| format!(", diff_triggered {s:.3}"))
        .unwrap_or_default();
    let sat_note = input
        .exception_satisfied
        .map(|s| format!(", exception_satisfied {s:.3}"))
        .unwrap_or_default();
    match input.disposition {
        CaseDismissalDisposition::Dismissed => {
            let reason_label = match input.reason {
                Some(DismissalReason::ConstructAbsent) => "governed construct absent".to_string(),
                Some(DismissalReason::DiffUnaffected) => "diff unaffected".to_string(),
                Some(DismissalReason::SanctionedException) => match input.matched_clause {
                    Some(n) => format!("sanctioned Exception #{n}"),
                    None => "sanctioned Exception".to_string(),
                },
                None => "procedural dismissal".to_string(),
            };
            format!(
                "Dismissed ({reason_label}) via discriminative screening (`{model}`: construct_present {construct_present:.3}{diff_note}, exception_claim {exception_claim:.3}{sat_note})."
            )
        }
        CaseDismissalDisposition::Escalated => format!(
            "Escalated directly to `audit` (unsanctioned exception claim across {escalated_count} exhibit(s)) via discriminative screening (`{model}`: exception_claim {exception_claim:.3}{sat_note}, construct_present {construct_present:.3}{diff_note})."
        ),
        CaseDismissalDisposition::Retained => {
            let mix_note = if dismissed_count > 0 || escalated_count > 0 {
                format!(
                    " ({retained_count} retained, {dismissed_count} dismissed, {escalated_count} escalated)"
                )
            } else {
                String::new()
            };
            format!(
                "Retained for `vet`{mix_note} via discriminative screening (`{model}`: construct_present {construct_present:.3}{diff_note}, exception_claim {exception_claim:.3}{sat_note})."
            )
        }
    }
}

fn evaluate_slice(
    slice: &VettingExhibitSlice,
    canon_ref: &str,
    exceptions: &[String],
    is_diff_filing: bool,
    params: &DiscriminativeDismissParams<'_>,
    provider: &dyn StructuredModelProvider,
) -> Result<SliceOutcome, DismissError> {
    let profile = DecisionBudgetProfile::for_model(params.dismiss_model);
    let items = build_dismiss_noul_items(slice, exceptions, is_diff_filing);
    let batches = partition_decision_items(
        &items,
        slice.state.len(),
        profile.max_nouls_per_call,
        profile.max_batch_chars,
        |(_, q)| q.len(),
    );

    let mut all_scores = BTreeMap::new();
    let mut resolved_model = params.dismiss_model.to_string();

    for batch in batches {
        let questions: BTreeMap<String, String> = batch.into_iter().collect();
        let decision_req = DecisionRequest {
            model_specifier: params.dismiss_model.to_string(),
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
                return Ok(SliceOutcome::OversizedRetain);
            }
            Err(err) => return Err(DismissError::Provider(err)),
        };

        resolved_model = decision_resp.resolved_model;
        for (key, raw_score) in decision_resp.scores {
            let normalized = normalize_vetting_score(raw_score).map_err(|detail| {
                DismissError::Provider(ProviderError::SchemaDecode {
                    model_specifier: params.dismiss_model.to_string(),
                    message: format!(
                        "invalid dismissal `noul` score `{key}` for `{canon_ref}`: {detail}"
                    ),
                })
            })?;
            all_scores.insert(key, normalized);
        }
    }

    let whole = extract_whole_scores(
        &all_scores,
        exceptions.len(),
        is_diff_filing,
        WholeScoreContext {
            canon_ref,
            model: params.dismiss_model,
        },
    )?;

    Ok(SliceOutcome::Scored(score_dismiss_slice(
        slice,
        exceptions.len(),
        whole,
        &all_scores,
        params.thresholds,
        resolved_model,
    )))
}
