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

//! Pass-2 tripartite multi-`Noul` salience triage for `apprise` (`docs/architecture/nodes/apprise.md` §4).

use super::decision::{append_canon_section, build_apprise_intent_prefix};
use super::{AppriseError, AppriseOptions};
use crate::caseload::{
    ApprisalStatus, CanonApprisalAssessment, CaseloadDiscovery, CaseloadIntake, CaseloadSurvey,
    SalienceStatus, normalize_unit_score,
};
use crate::concurrency::execute_bounded_stage_work;
use crate::discover::WorkspaceSnapshot;
use crate::provider::{
    DecisionBudgetProfile, DecisionRequest, DecisionResponse, ProviderError,
    StructuredModelProvider, partition_decision_items,
};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Default Pass-2 `direct_conflict` salience threshold (`docs/architecture/nodes/apprise.md` §4).
pub const DEFAULT_DIRECT_CONFLICT_THRESHOLD: f64 = 0.5;

/// Default Pass-2 `latent_omission` salience threshold (`docs/architecture/nodes/apprise.md` §4).
pub const DEFAULT_LATENT_OMISSION_THRESHOLD: f64 = 0.5;

/// Default Pass-2 `ambient_baseline` salience threshold (`docs/architecture/nodes/apprise.md` §4).
pub const DEFAULT_AMBIENT_BASELINE_THRESHOLD: f64 = 0.5;

const SALIENCE_NOULS_PER_CANON: usize = 3;
const MIN_SURVEY_SNIPPET_CHARS: usize = 128;

const DIRECT_CONFLICT_SUFFIX: &str = "::direct_conflict";
const LATENT_OMISSION_SUFFIX: &str = "::latent_omission";
const AMBIENT_BASELINE_SUFFIX: &str = "::ambient_baseline";

const DIRECT_CONFLICT_QUERY: &str = "\
Question: Does the prospective design intent as stated in `state` directly contradict, violate, \
or propose behavior incompatible with this canon?\n\
- Answer YES when carrying out the proposal as written would directly break or conflict with \
this canon's normative invariant.\n\
- Answer NO when the proposal does not contradict this canon (including when compliance depends \
only on routine implementation hygiene).";

const LATENT_OMISSION_QUERY: &str = "\
Question: If an implementer carried out the planned work strictly as written in `state`, would \
they overlook a required companion artifact, safeguard, or architectural contract mandated by \
this canon that is not explicitly addressed in the intent?\n\
- Answer YES when this canon mandates a specific companion update (such as architecture docs, \
SPEC, CLI/schema invariant, manifest, or targeted safeguard) that the intent omits or fails to \
account for.\n\
- Answer NO when the intent already accounts for it, or when the canon is merely a generic \
coding/PR/commit/testing hygiene rule.";

const AMBIENT_BASELINE_QUERY: &str = "\
Question: Would this canon apply generically to the vast majority of similar issues or pull \
requests in this repository as routine ambient hygiene (non-specific to this issue's distinctive \
design)?\n\
- Answer YES for universal PR/commit/git-workflow rules, general code-comment style, generic \
unit-testing expectations, or routine formatting/hygiene rules that apply to almost any change.\n\
- Answer NO for canons governing specific architectural invariants, contracts, subsystems, \
security/secret boundaries, or domain behaviors uniquely implicated by this issue.";

/// Normalized `[0.0, 1.0]` thresholds governing Pass-2 tripartite salience folding.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SalienceThresholds {
    pub direct_conflict: f64,
    pub latent_omission: f64,
    pub ambient_baseline: f64,
}

impl Default for SalienceThresholds {
    fn default() -> Self {
        Self {
            direct_conflict: DEFAULT_DIRECT_CONFLICT_THRESHOLD,
            latent_omission: DEFAULT_LATENT_OMISSION_THRESHOLD,
            ambient_baseline: DEFAULT_AMBIENT_BASELINE_THRESHOLD,
        }
    }
}

/// Deterministically folds Pass-2 tripartite `Noul` scores and the `references:` blind-spot guard
/// into a [`SalienceStatus`].
pub(crate) fn fold_salience_status(
    direct_conflict: f64,
    latent_omission: f64,
    ambient_baseline: f64,
    has_references: bool,
    thresholds: SalienceThresholds,
) -> SalienceStatus {
    if has_references
        || direct_conflict >= thresholds.direct_conflict
        || latent_omission >= thresholds.latent_omission
        || ambient_baseline < thresholds.ambient_baseline
    {
        SalienceStatus::Salient
    } else {
        SalienceStatus::Baseline
    }
}

#[derive(Clone)]
struct RenderedSalienceCanon {
    canon_ref: String,
    has_references: bool,
    direct_conflict_q: String,
    latent_omission_q: String,
    ambient_baseline_q: String,
}

impl RenderedSalienceCanon {
    fn total_chars(&self) -> usize {
        self.direct_conflict_q.len() + self.latent_omission_q.len() + self.ambient_baseline_q.len()
    }
}

struct SalienceCanonOutcome {
    status: SalienceStatus,
    direct_conflict: f64,
    latent_omission: f64,
    ambient_baseline: f64,
    preserved_by_references: bool,
}

fn truncate_on_char_boundary(text: &str, max_bytes: usize) -> (&str, bool) {
    if text.len() <= max_bytes {
        return (text, false);
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    (&text[..end], true)
}

/// Builds the Pass-2 shared `state` context from `.intake.intent`, scope, and `.survey.files`,
/// bounded to `max_state_chars` to respect the active model's `DecisionBudgetProfile`.
pub(super) fn build_salience_state(
    intake: &CaseloadIntake,
    discovery: &CaseloadDiscovery,
    survey: Option<&CaseloadSurvey>,
    max_state_chars: usize,
) -> String {
    let mut out = build_apprise_intent_prefix(intake, discovery);
    let Some(survey) = survey else {
        return out;
    };
    if survey.files.is_empty() || out.len() >= max_state_chars {
        return out;
    }

    let header = format!(
        "## Repository Identity Context (`.survey`, {} files)\n\n",
        survey.files.len()
    );
    if out.len().saturating_add(header.len()) >= max_state_chars {
        return out;
    }
    out.push_str(&header);

    for (path, file) in &survey.files {
        let file_header = format!("### Survey File: `{path}`\n```text\n");
        let file_footer = "\n```\n\n";
        let overhead = file_header.len() + file_footer.len();
        let remaining = max_state_chars.saturating_sub(out.len());
        if remaining <= overhead + MIN_SURVEY_SNIPPET_CHARS {
            break;
        }
        let content_budget = remaining - overhead;
        let trimmed = file.content.trim_end();
        let (snippet, clipped) = truncate_on_char_boundary(trimmed, content_budget);
        out.push_str(&file_header);
        out.push_str(snippet);
        if clipped {
            let _ = write!(out, "\n[... truncated for discriminative state budget]");
        }
        out.push_str(file_footer);
    }

    out
}

/// Input context for Pass-2 tripartite multi-`Noul` salience triage.
pub(super) struct Pass2SalienceContext<'a> {
    pub intake: &'a CaseloadIntake,
    pub discovery: &'a CaseloadDiscovery,
    pub survey: Option<&'a CaseloadSurvey>,
    pub workspace: &'a WorkspaceSnapshot,
    pub concurrency_limit: usize,
    pub thresholds: SalienceThresholds,
}

type PreparedSalienceBatch = (Vec<(String, bool)>, DecisionRequest);

fn prepare_salience_batches(
    options: &AppriseOptions,
    ctx: &Pass2SalienceContext<'_>,
    applicable_refs: &[String],
) -> Result<Vec<PreparedSalienceBatch>, AppriseError> {
    let apprise_model = &options.model;
    let budget = DecisionBudgetProfile::for_model(apprise_model);
    let shared_state = build_salience_state(
        ctx.intake,
        ctx.discovery,
        ctx.survey,
        budget.max_state_chars,
    );

    let mut rendered_canons = Vec::with_capacity(applicable_refs.len());
    for canon_ref in applicable_refs {
        let canon = ctx.workspace.canons.get(canon_ref).ok_or_else(|| {
            AppriseError::MissingCandidateCanon {
                canon_ref: canon_ref.clone(),
            }
        })?;
        let matched = ctx
            .discovery
            .triggers_join
            .get(canon_ref)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let mut base = String::with_capacity(640);
        append_canon_section(&mut base, canon_ref, canon, matched);

        rendered_canons.push(RenderedSalienceCanon {
            canon_ref: canon_ref.clone(),
            has_references: !canon.references.is_empty(),
            direct_conflict_q: format!("{base}{DIRECT_CONFLICT_QUERY}"),
            latent_omission_q: format!("{base}{LATENT_OMISSION_QUERY}"),
            ambient_baseline_q: format!("{base}{AMBIENT_BASELINE_QUERY}"),
        });
    }

    let max_canons_from_nouls = (budget.max_nouls_per_call / SALIENCE_NOULS_PER_CANON).max(1);
    let max_canons_per_call = options
        .max_canons_per_call
        .map_or(max_canons_from_nouls, |n| n.min(max_canons_from_nouls))
        .max(1);

    let batches = partition_decision_items(
        &rendered_canons,
        shared_state.len(),
        max_canons_per_call,
        budget.max_batch_chars,
        RenderedSalienceCanon::total_chars,
    );

    let total_batches = batches.len();
    let mut prepared = Vec::with_capacity(total_batches);
    for (idx, batch_items) in batches.into_iter().enumerate() {
        let mut batch_meta = Vec::with_capacity(batch_items.len());
        let mut questions = BTreeMap::new();
        for item in batch_items {
            questions.insert(
                format!("{}{DIRECT_CONFLICT_SUFFIX}", item.canon_ref),
                item.direct_conflict_q,
            );
            questions.insert(
                format!("{}{LATENT_OMISSION_SUFFIX}", item.canon_ref),
                item.latent_omission_q,
            );
            questions.insert(
                format!("{}{AMBIENT_BASELINE_SUFFIX}", item.canon_ref),
                item.ambient_baseline_q,
            );
            batch_meta.push((item.canon_ref, item.has_references));
        }
        let call_label = Some(if total_batches > 1 {
            format!("salience batch {}/{total_batches}", idx + 1)
        } else {
            "salience".to_string()
        });
        prepared.push((
            batch_meta,
            DecisionRequest {
                model_specifier: apprise_model.clone(),
                state: shared_state.clone(),
                questions,
                timeout: options.timeout,
                call_label,
            },
        ));
    }
    Ok(prepared)
}

fn apply_salience_outcomes(
    assessments: &mut BTreeMap<String, CanonApprisalAssessment>,
    batch_maps: Vec<BTreeMap<String, SalienceCanonOutcome>>,
) {
    for batch_outcomes in batch_maps {
        for (canon_ref, outcome) in batch_outcomes {
            if let Some(assessment) = assessments.get_mut(&canon_ref) {
                let ref_note = if outcome.preserved_by_references {
                    ", references"
                } else {
                    ""
                };
                let tag = format!(
                    " [{}: conflict={:.2}, omission={:.2}, baseline={:.2}{ref_note}]",
                    outcome.status.as_str(),
                    outcome.direct_conflict,
                    outcome.latent_omission,
                    outcome.ambient_baseline,
                );
                assessment.apprisal_summary.push_str(&tag);
                *assessment = assessment.clone().with_salience(
                    outcome.status,
                    outcome.direct_conflict,
                    outcome.latent_omission,
                    outcome.ambient_baseline,
                );
            }
        }
    }
}

/// Executes Pass-2 tripartite multi-`Noul` salience triage strictly over `"applicable"` canons,
/// enriching `assessments` in place. Returns `Ok(true)` when Pass 2 ran (at least one applicable
/// canon) or `Ok(false)` when zero applicable canons survived Pass 1.
pub(super) fn execute_pass2_salience(
    options: &AppriseOptions,
    ctx: &Pass2SalienceContext<'_>,
    assessments: &mut BTreeMap<String, CanonApprisalAssessment>,
    provider: &dyn StructuredModelProvider,
) -> Result<bool, AppriseError> {
    let applicable_refs: Vec<String> = assessments
        .iter()
        .filter(|(_, a)| a.apprisal_status == ApprisalStatus::Applicable)
        .map(|(k, _)| k.clone())
        .collect();

    if applicable_refs.is_empty() {
        return Ok(false);
    }

    let prepared = prepare_salience_batches(options, ctx, &applicable_refs)?;
    let total_batches = prepared.len();
    let apprise_model = &options.model;
    let thresholds = ctx.thresholds;

    let batch_maps = execute_bounded_stage_work(
        &prepared,
        ctx.concurrency_limit,
        provider,
        |idx, (batch_meta, request)| {
            let batch_outcomes = provider
                .evaluate_decisions(request)
                .and_then(|response| {
                    fold_salience_batch(&response, batch_meta, thresholds, apprise_model)
                })
                .map_err(|err| AppriseError::from_batch_call(idx + 1, total_batches, err))?;
            let label = format!(
                "salience batch {}/{total_batches} ({} canons)",
                idx + 1,
                batch_meta.len()
            );
            Ok::<_, AppriseError>((batch_outcomes, label))
        },
    )?;

    apply_salience_outcomes(assessments, batch_maps);
    Ok(true)
}

fn read_dimension_score(
    response: &DecisionResponse,
    canon_ref: &str,
    suffix: &str,
    model_specifier: &str,
) -> Result<f64, ProviderError> {
    let key = format!("{canon_ref}{suffix}");
    let raw = response
        .scores
        .get(&key)
        .copied()
        .ok_or_else(|| ProviderError::SchemaDecode {
            model_specifier: model_specifier.to_string(),
            message: format!("missing Pass-2 salience decision score for `{key}`"),
        })?;
    normalize_unit_score(raw).map_err(|detail| ProviderError::SchemaDecode {
        model_specifier: model_specifier.to_string(),
        message: format!("invalid Pass-2 salience score for `{key}`: {detail}"),
    })
}

fn fold_salience_batch(
    response: &DecisionResponse,
    batch_meta: &[(String, bool)],
    thresholds: SalienceThresholds,
    model_specifier: &str,
) -> Result<BTreeMap<String, SalienceCanonOutcome>, ProviderError> {
    let mut out = BTreeMap::new();
    for (canon_ref, has_references) in batch_meta {
        let direct_conflict =
            read_dimension_score(response, canon_ref, DIRECT_CONFLICT_SUFFIX, model_specifier)?;
        let latent_omission =
            read_dimension_score(response, canon_ref, LATENT_OMISSION_SUFFIX, model_specifier)?;
        let ambient_baseline = read_dimension_score(
            response,
            canon_ref,
            AMBIENT_BASELINE_SUFFIX,
            model_specifier,
        )?;
        let status = fold_salience_status(
            direct_conflict,
            latent_omission,
            ambient_baseline,
            *has_references,
            thresholds,
        );
        let would_be_baseline_without_refs = *has_references
            && direct_conflict < thresholds.direct_conflict
            && latent_omission < thresholds.latent_omission
            && ambient_baseline >= thresholds.ambient_baseline;
        out.insert(
            canon_ref.clone(),
            SalienceCanonOutcome {
                status,
                direct_conflict,
                latent_omission,
                ambient_baseline,
                preserved_by_references: would_be_baseline_without_refs,
            },
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caseload::{DiscoveryMode, SurveyFile};

    #[test]
    fn test_fold_salience_status_truth_table() {
        let t = SalienceThresholds::default();

        // Pure ambient baseline with no conflict, no omission, no references -> Baseline.
        assert_eq!(
            fold_salience_status(0.10, 0.15, 0.92, false, t),
            SalienceStatus::Baseline
        );

        // Direct conflict triggers Salient even when ambient_baseline is high.
        assert_eq!(
            fold_salience_status(0.65, 0.10, 0.90, false, t),
            SalienceStatus::Salient
        );

        // Latent omission triggers Salient even when ambient_baseline is high.
        assert_eq!(
            fold_salience_status(0.05, 0.55, 0.88, false, t),
            SalienceStatus::Salient
        );

        // Non-ambient canon (ambient_baseline < threshold) triggers Salient.
        assert_eq!(
            fold_salience_status(0.10, 0.10, 0.25, false, t),
            SalienceStatus::Salient
        );

        // Boundary conditions: >= for conflict/omission, < for ambient_baseline.
        assert_eq!(
            fold_salience_status(0.50, 0.0, 0.99, false, t),
            SalienceStatus::Salient
        );
        assert_eq!(
            fold_salience_status(0.0, 0.50, 0.99, false, t),
            SalienceStatus::Salient
        );
        assert_eq!(
            fold_salience_status(0.0, 0.0, 0.50, false, t),
            SalienceStatus::Baseline
        );

        // Unconditional `references:` blind-spot guard preserves Salient.
        assert_eq!(
            fold_salience_status(0.01, 0.01, 0.99, true, t),
            SalienceStatus::Salient
        );
    }

    #[test]
    fn test_build_salience_state_grounds_survey_and_respects_budget() {
        let intake = CaseloadIntake {
            intent: Some("Add new Pass-2 salience triage to apprise".to_string()),
            ..CaseloadIntake::default()
        };
        let discovery = CaseloadDiscovery {
            mode: DiscoveryMode::AllCanons,
            ..CaseloadDiscovery::default()
        };

        // Absent survey degrades cleanly to intent + scope.
        let without_survey = build_salience_state(&intake, &discovery, None, 10_000);
        assert!(without_survey.contains("Add new Pass-2 salience triage"));
        assert!(!without_survey.contains("Repository Identity Context"));

        // Populated survey injects files and respects tight budget cap.
        let mut files = BTreeMap::new();
        files.insert(
            "AGENTS.md".to_string(),
            SurveyFile {
                content: "A".repeat(400),
                chars: 400,
                original_chars: 400,
                truncated: false,
            },
        );
        files.insert(
            "Cargo.toml".to_string(),
            SurveyFile {
                content: "version = \"0.9.0\"\n".to_string(),
                chars: 18,
                original_chars: 18,
                truncated: false,
            },
        );
        let survey = CaseloadSurvey {
            files,
            ..CaseloadSurvey::default()
        };

        let generous = build_salience_state(&intake, &discovery, Some(&survey), 10_000);
        assert!(generous.contains("Repository Identity Context"));
        assert!(generous.contains("### Survey File: `AGENTS.md`"));
        assert!(generous.contains("### Survey File: `Cargo.toml`"));

        let tight_budget = without_survey.len() + 300;
        let bounded = build_salience_state(&intake, &discovery, Some(&survey), tight_budget);
        assert!(bounded.contains("AGENTS.md"));
        assert!(bounded.contains("truncated for discriminative state budget"));
        assert!(!bounded.contains("Cargo.toml"));
    }
}
