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

//! Discriminative dual-noul execution and positive-polarity routing for `trial`
//! (`docs/architecture/nodes/trial.md` §4.3–§4.4).

use super::prompts::{WHOLE_COMPLIANT_KEY, WHOLE_VIOLATES_KEY, build_trial_noul_questions};
use super::tiler::{
    TrialSubSpan, post_image_lines_from_exhibit, render_fenced_exhibit, tile_exhibit_subspans,
};
use super::{PreparedTrialCase, TrialError};
use crate::audit::{
    build_shared_case_header, extract_file_exhibit_lines, is_metadata_plane_id,
    resolve_canon_reference_paths,
};
use crate::caseload::{
    CanonTrialAssessment, CaseloadDiscovery, CaseloadIntake, TrialAnchor, TrialDisposition,
    TrialEscalationReason, TrialOrigin, TrialThresholdBand, canonicalize_trial_anchors,
    normalize_trial_score,
};
use crate::concurrency::execute_bounded_stage_work;
use crate::discover::WorkspaceSnapshot;
use crate::provider::{
    DecisionBudgetProfile, DecisionRequest, ProviderError, StructuredModelProvider,
    is_decision_context_limit_error,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::time::Duration;

pub(super) struct DiscriminativeTrialParams<'a> {
    pub(super) trial_model: &'a str,
    pub(super) thresholds: TrialThresholdBand,
    pub(super) concurrency_limit: usize,
    pub(super) timeout: Duration,
    pub(super) diff_head_lines: usize,
    pub(super) intake: &'a CaseloadIntake,
    pub(super) discovery: &'a CaseloadDiscovery,
    pub(super) workspace: &'a WorkspaceSnapshot,
}

pub(super) fn execute_discriminative_trial(
    prepared_cases: &[PreparedTrialCase<'_>],
    params: &DiscriminativeTrialParams<'_>,
    provider: &dyn StructuredModelProvider,
) -> Result<BTreeMap<String, CanonTrialAssessment>, TrialError> {
    let evaluated = execute_bounded_stage_work(
        prepared_cases,
        params.concurrency_limit,
        provider,
        |_idx, case| {
            let assessment = evaluate_single_case(case, params, provider)?;
            let label = format!("{} ({})", case.canon_ref, assessment.disposition.as_str());
            Ok::<_, TrialError>(((case.canon_ref.clone(), assessment), label))
        },
    )?;

    Ok(evaluated.into_iter().collect())
}

fn oversized_escalation_assessment(origin: TrialOrigin) -> CanonTrialAssessment {
    CanonTrialAssessment {
        trial_summary:
            "Contested exhibits exceed discriminative context ceiling; escalated fail-closed for `audit`."
                .to_string(),
        disposition: TrialDisposition::Escalated,
        origin,
        escalation_reason: Some(TrialEscalationReason::OversizedFallback),
        compliant_score: None,
        violates_score: None,
        anchors: Vec::new(),
    }
}

fn build_case_exhibit_bodies(
    case: &PreparedTrialCase<'_>,
    params: &DiscriminativeTrialParams<'_>,
) -> (Vec<TrialSubSpan>, String, String) {
    let mut all_spans: Vec<TrialSubSpan> = Vec::new();
    let mut fenced_body = String::new();
    let mut unfenced_body = String::new();
    let mut next_span_idx = 1usize;

    for exhibit in &case.admitted_exhibits {
        if is_metadata_plane_id(&exhibit.file_path) {
            continue;
        }
        let lines = extract_file_exhibit_lines(
            &exhibit.file_path,
            params.intake,
            params.workspace,
            params.diff_head_lines,
        )
        .map(|(_, exhibit_lines)| post_image_lines_from_exhibit(&exhibit_lines))
        .unwrap_or_default();

        let spans = tile_exhibit_subspans(&exhibit.file_path, lines, next_span_idx);
        if !spans.is_empty() {
            next_span_idx += spans.len();
            let _ = writeln!(
                fenced_body,
                "\n{}",
                render_fenced_exhibit(&exhibit.file_path, &spans)
            );
            let _ = writeln!(unfenced_body, "\n### Exhibit: `{}`", exhibit.file_path);
            for span in &spans {
                for line in &span.lines {
                    let _ = writeln!(
                        unfenced_body,
                        "{:>4} | {}{}",
                        line.line_num, line.prefix, line.text
                    );
                }
            }
            all_spans.extend(spans);
        }
    }
    (all_spans, fenced_body, unfenced_body)
}

fn extract_span_scores(
    all_spans: &[TrialSubSpan],
    include_spans: bool,
    scores: &BTreeMap<String, f64>,
) -> Vec<(TrialAnchor, f64)> {
    if !include_spans {
        return Vec::new();
    }
    all_spans
        .iter()
        .map(|span| {
            let raw = scores
                .get(&format!("span_violates:{}", span.span_id))
                .copied()
                .unwrap_or(0.0);
            let violation_score = normalize_trial_score(raw).unwrap_or(0.0);
            (
                TrialAnchor {
                    path: span.file_path.clone(),
                    start_line: span.start_line,
                    end_line: span.end_line,
                    violation_score,
                },
                violation_score,
            )
        })
        .collect()
}

fn evaluate_single_case(
    case: &PreparedTrialCase<'_>,
    params: &DiscriminativeTrialParams<'_>,
    provider: &dyn StructuredModelProvider,
) -> Result<CanonTrialAssessment, TrialError> {
    let profile = DecisionBudgetProfile::for_model(params.trial_model);
    let max_state_chars = profile.max_state_chars;

    let admitted_file_paths: BTreeSet<String> = case
        .admitted_exhibits
        .iter()
        .map(|e| e.file_path.as_str())
        .filter(|id| !is_metadata_plane_id(id))
        .map(ToString::to_string)
        .collect();
    let reference_paths = resolve_canon_reference_paths(case.canon, params.workspace);

    let base_header = build_shared_case_header(
        &case.canon_ref,
        case.canon,
        &case.admitted_exhibits,
        &admitted_file_paths,
        &reference_paths,
        params.intake,
        params.discovery,
        params.workspace,
    );

    let (all_spans, fenced_body, unfenced_body) = build_case_exhibit_bodies(case, params);

    let fenced_state = if fenced_body.is_empty() {
        base_header.clone()
    } else {
        format!("{base_header}\n## Admitted Exhibits (Sub-Span Localized)\n{fenced_body}")
    };

    let unfenced_state = if unfenced_body.is_empty() {
        base_header
    } else {
        format!("{base_header}\n## Admitted Exhibits\n{unfenced_body}")
    };

    // Determine whether per-span nouls fit within the active model's single-batch Noul ceiling.
    let total_span_nouls = 2 + all_spans.len();
    let include_spans = !all_spans.is_empty()
        && total_span_nouls <= profile.max_nouls_per_call
        && fenced_state.len() <= max_state_chars;

    let state = if include_spans {
        fenced_state
    } else if unfenced_state.len() <= max_state_chars {
        unfenced_state
    } else {
        return Ok(oversized_escalation_assessment(case.origin));
    };

    let questions = build_trial_noul_questions(&all_spans, include_spans);
    let request = DecisionRequest {
        model_specifier: params.trial_model.to_string(),
        state,
        questions,
        timeout: params.timeout,
        call_label: Some(format!("trial:{}", case.canon_ref)),
    };

    let response = match provider.evaluate_decisions(&request) {
        Ok(resp) => resp,
        Err(ProviderError::HttpStatus {
            status_code: 400,
            ref detail,
            ..
        }) if is_decision_context_limit_error(detail) => {
            return Ok(oversized_escalation_assessment(case.origin));
        }
        Err(err) => return Err(TrialError::Provider(err)),
    };

    let compliant_score = normalize_trial_score(
        response
            .scores
            .get(WHOLE_COMPLIANT_KEY)
            .copied()
            .unwrap_or(0.5),
    )
    .unwrap_or(0.5);
    let violates_score = normalize_trial_score(
        response
            .scores
            .get(WHOLE_VIOLATES_KEY)
            .copied()
            .unwrap_or(0.5),
    )
    .unwrap_or(0.5);

    let span_scores = extract_span_scores(&all_spans, include_spans, &response.scores);

    Ok(route_trial_scores(
        case.origin,
        DualNoulScores {
            compliant: compliant_score,
            violates: violates_score,
        },
        &span_scores,
        !admitted_file_paths.is_empty(),
        params.thresholds,
    ))
}

/// Paired affirmative-polarity whole-case probabilities returned by `trial`'s dual-noul pass.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct DualNoulScores {
    pub(super) compliant: f64,
    pub(super) violates: f64,
}

/// Maps whole-case `DualNoulScores` and per-span violation scores against `band` to produce a
/// `Cleared`, `Failed` (with localized anchors), or `Escalated` `CanonTrialAssessment`.
pub(super) fn route_trial_scores(
    origin: TrialOrigin,
    scores: DualNoulScores,
    span_scores: &[(TrialAnchor, f64)],
    has_file_exhibits: bool,
    band: TrialThresholdBand,
) -> CanonTrialAssessment {
    let compliant_score = scores.compliant;
    let violates_score = scores.violates;
    // Affirmative-polarity dual-noul gating (#802 calibration):
    // both `compliant` and `violates` are affirmative nouls evaluated in a single shared-prefix pass.
    let clear_activated = compliant_score >= band.clear_threshold;
    let fail_activated = violates_score >= band.fail_threshold;

    if fail_activated && !clear_activated {
        let mut anchors: Vec<TrialAnchor> = span_scores
            .iter()
            .filter(|(_, score)| *score >= band.fail_threshold)
            .map(|(anchor, _)| anchor.clone())
            .collect();
        if anchors.is_empty()
            && let Some((best, _)) = span_scores.iter().max_by(|(_, a), (_, b)| a.total_cmp(b))
        {
            anchors.push(best.clone());
        }
        canonicalize_trial_anchors(&mut anchors);

        return CanonTrialAssessment {
            trial_summary: format!(
                "Confirmed violation by `trial` (violates={violates_score:.2}, compliant={compliant_score:.2}, {} localized anchor(s)).",
                anchors.len()
            ),
            disposition: TrialDisposition::Failed,
            origin,
            escalation_reason: None,
            compliant_score: Some(compliant_score),
            violates_score: Some(violates_score),
            anchors,
        };
    }

    if clear_activated && !fail_activated {
        if origin == TrialOrigin::Both {
            return CanonTrialAssessment {
                trial_summary: format!(
                    "Retained contested exhibits cleared (compliant={compliant_score:.2}, violates={violates_score:.2}), but escalated to `audit` for `dismiss`-escalated exception exhibits."
                ),
                disposition: TrialDisposition::Escalated,
                origin,
                escalation_reason: Some(TrialEscalationReason::UnsanctionedException),
                compliant_score: Some(compliant_score),
                violates_score: Some(violates_score),
                anchors: Vec::new(),
            };
        }
        return CanonTrialAssessment {
            trial_summary: format!(
                "Cleared as false alarm by `trial` (compliant={compliant_score:.2}, violates={violates_score:.2})."
            ),
            disposition: TrialDisposition::Cleared,
            origin,
            escalation_reason: None,
            compliant_score: Some(compliant_score),
            violates_score: Some(violates_score),
            anchors: Vec::new(),
        };
    }

    let reason = if clear_activated && fail_activated {
        TrialEscalationReason::DualActivation
    } else if origin == TrialOrigin::Both {
        TrialEscalationReason::UnsanctionedException
    } else if !has_file_exhibits {
        TrialEscalationReason::NonLocalizedMidband
    } else {
        TrialEscalationReason::AmbiguousMidband
    };

    CanonTrialAssessment {
        trial_summary: format!(
            "Escalated to `audit` by `trial` ({}, compliant={compliant_score:.2}, violates={violates_score:.2}).",
            reason.as_str()
        ),
        disposition: TrialDisposition::Escalated,
        origin,
        escalation_reason: Some(reason),
        compliant_score: Some(compliant_score),
        violates_score: Some(violates_score),
        anchors: Vec::new(),
    }
}
