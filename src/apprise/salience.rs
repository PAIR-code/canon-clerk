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
    SalienceScores, SalienceStatus, SalienceThresholds, normalize_unit_score,
};
use crate::concurrency::execute_bounded_stage_work;
use crate::discover::WorkspaceSnapshot;
use crate::provider::{
    DecisionBudgetProfile, DecisionRequest, DecisionResponse, ProviderError,
    StructuredModelProvider, partition_decision_items,
};
use std::collections::BTreeMap;
use std::fmt::Write as _;

const DEFAULT_SALIENCE_THRESHOLD: f64 = 0.5;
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

pub(super) const fn default_salience_thresholds() -> SalienceThresholds {
    SalienceThresholds {
        direct_conflict: DEFAULT_SALIENCE_THRESHOLD,
        latent_omission: DEFAULT_SALIENCE_THRESHOLD,
        ambient_baseline: DEFAULT_SALIENCE_THRESHOLD,
    }
}

fn fold_salience_status(
    scores: SalienceScores,
    has_references: bool,
    thresholds: SalienceThresholds,
) -> SalienceStatus {
    if has_references
        || scores.direct_conflict >= thresholds.direct_conflict
        || scores.latent_omission >= thresholds.latent_omission
        || scores.ambient_baseline < thresholds.ambient_baseline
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
    scores: SalienceScores,
    preserved_by_references: bool,
}

fn truncate_on_char_boundary(text: &str, max_bytes: usize) -> (&str, bool) {
    if text.len() <= max_bytes {
        return (text, false);
    }
    (&text[..text.floor_char_boundary(max_bytes)], true)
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
                    outcome.scores.direct_conflict,
                    outcome.scores.latent_omission,
                    outcome.scores.ambient_baseline,
                );
                assessment.apprisal_summary.push_str(&tag);
                *assessment = assessment
                    .clone()
                    .with_salience(outcome.status, outcome.scores);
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

#[derive(Clone, Copy)]
enum SalienceDimension {
    DirectConflict,
    LatentOmission,
    AmbientBaseline,
}

impl SalienceDimension {
    const fn suffix(self) -> &'static str {
        match self {
            Self::DirectConflict => DIRECT_CONFLICT_SUFFIX,
            Self::LatentOmission => LATENT_OMISSION_SUFFIX,
            Self::AmbientBaseline => AMBIENT_BASELINE_SUFFIX,
        }
    }
}

struct DimensionScoreLookup<'a> {
    canon_ref: &'a str,
    dimension: SalienceDimension,
    model_specifier: &'a str,
}

fn read_dimension_score(
    response: &DecisionResponse,
    lookup: &DimensionScoreLookup<'_>,
) -> Result<f64, ProviderError> {
    let key = format!("{}{}", lookup.canon_ref, lookup.dimension.suffix());
    let raw = response
        .scores
        .get(&key)
        .copied()
        .ok_or_else(|| ProviderError::SchemaDecode {
            model_specifier: lookup.model_specifier.to_string(),
            message: format!("missing Pass-2 salience decision score for `{key}`"),
        })?;
    normalize_unit_score(raw).map_err(|detail| ProviderError::SchemaDecode {
        model_specifier: lookup.model_specifier.to_string(),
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
        let direct_conflict = read_dimension_score(
            response,
            &DimensionScoreLookup {
                canon_ref,
                dimension: SalienceDimension::DirectConflict,
                model_specifier,
            },
        )?;
        let latent_omission = read_dimension_score(
            response,
            &DimensionScoreLookup {
                canon_ref,
                dimension: SalienceDimension::LatentOmission,
                model_specifier,
            },
        )?;
        let ambient_baseline = read_dimension_score(
            response,
            &DimensionScoreLookup {
                canon_ref,
                dimension: SalienceDimension::AmbientBaseline,
                model_specifier,
            },
        )?;
        let scores = SalienceScores {
            direct_conflict,
            latent_omission,
            ambient_baseline,
        };
        let status = fold_salience_status(scores, *has_references, thresholds);
        let would_be_baseline_without_refs = *has_references
            && direct_conflict < thresholds.direct_conflict
            && latent_omission < thresholds.latent_omission
            && ambient_baseline >= thresholds.ambient_baseline;
        out.insert(
            canon_ref.clone(),
            SalienceCanonOutcome {
                status,
                scores,
                preserved_by_references: would_be_baseline_without_refs,
            },
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apprise::execute_apprise;
    use crate::canon::ParseCanonOptions;
    use crate::caseload::{
        Caseload, CaseloadValidation, DEFAULT_LOCAL_DISCRIMINATOR_MODEL, DiscoveryMode, SurveyFile,
    };
    use crate::provider::{GenerationRequest, GenerationResponse, TokenUsage};
    use std::sync::Mutex;

    struct ScriptedSalienceProvider {
        requests: Mutex<Vec<DecisionRequest>>,
        scores: BTreeMap<String, f64>,
    }

    impl ScriptedSalienceProvider {
        fn new(scores: BTreeMap<String, f64>) -> Self {
            Self {
                requests: Mutex::new(Vec::new()),
                scores,
            }
        }

        fn recorded_requests(&self) -> Vec<DecisionRequest> {
            self.requests.lock().expect("lock requests").clone()
        }
    }

    impl StructuredModelProvider for ScriptedSalienceProvider {
        fn generate_structured(
            &self,
            _request: &GenerationRequest,
        ) -> Result<GenerationResponse, ProviderError> {
            unreachable!("apprise must not call generate_structured")
        }

        fn evaluate_decisions(
            &self,
            request: &DecisionRequest,
        ) -> Result<DecisionResponse, ProviderError> {
            self.requests
                .lock()
                .expect("lock requests")
                .push(request.clone());
            let mut out = BTreeMap::new();
            for key in request.questions.keys() {
                let score = self.scores.get(key).copied().unwrap_or(0.9);
                out.insert(key.clone(), score);
            }
            Ok(DecisionResponse {
                scores: out,
                resolved_model: "gemini-decision-2".to_string(),
                latency: std::time::Duration::from_millis(25),
                usage: TokenUsage::default(),
            })
        }
    }

    mod salience_triage {
        use super::*;

        #[test]
        fn test_execute_apprise_partitions_salient_baseline_and_preserves_references() {
            let ws = WorkspaceSnapshot::new()
                .with_canon_markdown(
                    "---\ntags: [cli]\n---\nConflict canon invariant.\n",
                    &ParseCanonOptions::with_source_ref(".canons/conflict.md"),
                )
                .with_canon_markdown(
                    "---\ntags: [docs]\n---\nOmission canon invariant.\n",
                    &ParseCanonOptions::with_source_ref(".canons/omission.md"),
                )
                .with_canon_markdown(
                    "---\ntags: [arch]\n---\nNon-ambient canon invariant.\n",
                    &ParseCanonOptions::with_source_ref(".canons/specific.md"),
                )
                .with_canon_markdown(
                    "---\ntags: [comments]\n---\nAmbient hygiene invariant.\n",
                    &ParseCanonOptions::with_source_ref(".canons/baseline.md"),
                )
                .with_canon_markdown(
                    "---\nreferences:\n  - SPEC.md\n---\nReferenced alignment invariant.\n",
                    &ParseCanonOptions::with_source_ref(".canons/with-refs.md"),
                );

            let scores = BTreeMap::from([
                (".canons/conflict.md::direct_conflict".to_string(), 0.72),
                (".canons/conflict.md::latent_omission".to_string(), 0.10),
                (".canons/conflict.md::ambient_baseline".to_string(), 0.90),
                (".canons/omission.md::direct_conflict".to_string(), 0.08),
                (".canons/omission.md::latent_omission".to_string(), 0.65),
                (".canons/omission.md::ambient_baseline".to_string(), 0.88),
                (".canons/specific.md::direct_conflict".to_string(), 0.12),
                (".canons/specific.md::latent_omission".to_string(), 0.14),
                (".canons/specific.md::ambient_baseline".to_string(), 0.22),
                (".canons/baseline.md::direct_conflict".to_string(), 0.05),
                (".canons/baseline.md::latent_omission".to_string(), 0.09),
                (".canons/baseline.md::ambient_baseline".to_string(), 0.94),
                (".canons/with-refs.md::direct_conflict".to_string(), 0.02),
                (".canons/with-refs.md::latent_omission".to_string(), 0.03),
                (".canons/with-refs.md::ambient_baseline".to_string(), 0.98),
            ]);
            let provider = ScriptedSalienceProvider::new(scores);

            let caseload = Caseload::new()
                .with_intake(CaseloadIntake {
                    intent: Some("Add new CLI flag".to_string()),
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery {
                    mode: DiscoveryMode::AllCanons,
                    candidate_canons: vec![
                        ".canons/baseline.md".to_string(),
                        ".canons/conflict.md".to_string(),
                        ".canons/omission.md".to_string(),
                        ".canons/specific.md".to_string(),
                        ".canons/with-refs.md".to_string(),
                    ],
                    ..CaseloadDiscovery::default()
                })
                .with_validation(CaseloadValidation::default());

            let out = execute_apprise(&AppriseOptions::default(), caseload, &ws, &provider)
                .expect("two-pass apprise");
            let apprisal = out.apprisal.expect("apprisal populated");

            assert!(apprisal.has_salience_triage());
            assert_eq!(apprisal.salient_count(), 4);
            assert_eq!(apprisal.baseline_count(), 1);
            assert_eq!(
                apprisal.assessments[".canons/conflict.md"].salience_status,
                Some(SalienceStatus::Salient)
            );
            assert_eq!(
                apprisal.assessments[".canons/omission.md"].salience_status,
                Some(SalienceStatus::Salient)
            );
            assert_eq!(
                apprisal.assessments[".canons/specific.md"].salience_status,
                Some(SalienceStatus::Salient)
            );
            assert_eq!(
                apprisal.assessments[".canons/with-refs.md"].salience_status,
                Some(SalienceStatus::Salient)
            );
            assert_eq!(
                apprisal.assessments[".canons/baseline.md"].salience_status,
                Some(SalienceStatus::Baseline)
            );
        }
    }

    mod survey_grounding {
        use super::*;

        #[test]
        fn test_pass2_grounds_survey_files_and_truncates_within_local_state_budget() {
            let ws = WorkspaceSnapshot::new().with_canon_markdown(
                "---\ntags: [cli]\n---\nCLI invariant.\n",
                &ParseCanonOptions::with_source_ref(".canons/cli.md"),
            );
            let oversized_len = DecisionBudgetProfile::for_model(DEFAULT_LOCAL_DISCRIMINATOR_MODEL)
                .max_state_chars
                + 4_000;
            let mut files = BTreeMap::new();
            files.insert(
                "AGENTS.md".to_string(),
                SurveyFile {
                    content: "A".repeat(oversized_len),
                    chars: oversized_len,
                    original_chars: oversized_len,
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
            let caseload = Caseload::new()
                .with_intake(CaseloadIntake {
                    intent: Some("Add Pass-2 salience".to_string()),
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery {
                    mode: DiscoveryMode::AllCanons,
                    candidate_canons: vec![".canons/cli.md".to_string()],
                    ..CaseloadDiscovery::default()
                })
                .with_survey(CaseloadSurvey {
                    files,
                    ..CaseloadSurvey::default()
                })
                .with_validation(CaseloadValidation::default());

            let provider = ScriptedSalienceProvider::new(BTreeMap::new());
            let opts = AppriseOptions {
                model: DEFAULT_LOCAL_DISCRIMINATOR_MODEL.to_string(),
                ..AppriseOptions::default()
            };
            let _ = execute_apprise(&opts, caseload, &ws, &provider)
                .expect("local-budget pass2 apprise");

            let reqs = provider.recorded_requests();
            assert_eq!(reqs.len(), 2);
            assert!(!reqs[0].state.contains("Repository Identity Context"));
            assert!(reqs[1].state.contains("Repository Identity Context"));
            assert!(reqs[1].state.contains("AGENTS.md"));
            assert!(
                reqs[1]
                    .state
                    .contains("truncated for discriminative state budget")
            );
        }
    }
}
