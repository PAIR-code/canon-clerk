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

//! Core domain execution engine for the `advise` Caseload DAG stage (`docs/architecture/nodes/advise.md`).

mod decode;
mod prompt;

use crate::caseload::{
    ApprisalStatus, CanonApprisalAssessment, Caseload, CaseloadAdvisory,
    DEFAULT_ADVISE_THINKING_LEVEL, DEFAULT_GOOGLE_GENERATOR_MODEL, SalienceStatus, ThinkingLevel,
};
use crate::discover::WorkspaceSnapshot;
use crate::provider::{
    DEFAULT_GENERATION_TIMEOUT, GenerationRequest, ProviderError, StructuredModelProvider,
};
use decode::decode_advisory;
use prompt::{ADVISE_SYSTEM_INSTRUCTION, build_advise_prompt, build_advise_schema};
use std::collections::BTreeSet;
use std::fmt;
use std::time::Duration;

/// Composition-projected runtime parameters for [`execute_advise`] (`docs/architecture/nodes/advise.md` §4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdviseOptions {
    /// Canonical `<provider>:<model>` `Generator` specifier projected from `caseload.config.nodes.advise`.
    pub model: String,
    /// Optional qualitative extended-thinking effort tier (defaults to `"low"` when unset alongside `reasoning_budget`).
    pub thinking_level: Option<ThinkingLevel>,
    /// Optional explicit reasoning token budget (mutually exclusive with `thinking_level`). When `None`, no explicit token budget override is sent and reasoning defers to `thinking_level` (defaulting to `"low"` when both are omitted).
    pub reasoning_budget: Option<u32>,
    /// Wire-only per-attempt timeout ceiling.
    pub timeout: Duration,
}

impl Default for AdviseOptions {
    fn default() -> Self {
        Self {
            model: DEFAULT_GOOGLE_GENERATOR_MODEL.to_string(),
            thinking_level: Some(DEFAULT_ADVISE_THINKING_LEVEL),
            reasoning_budget: None,
            timeout: DEFAULT_GENERATION_TIMEOUT,
        }
    }
}

/// Domain errors produced during `advise` execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdviseError {
    /// Upstream `.intake` namespace is missing on the incoming `Caseload`.
    MissingIntake,
    /// Prospective design intent (`.intake.intent`) is missing or blank.
    MissingIntent,
    /// Upstream `.apprisal` namespace is missing on the incoming `Caseload`.
    MissingApprisal,
    /// Upstream candidate canon static validation failed (`.validation.has_errors == true`).
    ValidationFailed,
    /// Generative provider transport, authentication, or structured-decoding failure.
    Provider(ProviderError),
}

impl fmt::Display for AdviseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingIntake => write!(
                f,
                "Cannot execute `advise` without an upstream `.intake` record.\n  \
                 Hint: Run `canon-clerk advise --intent <TEXT>` or supply `--caseload <PATH|->` with `.intake` populated."
            ),
            Self::MissingIntent => write!(
                f,
                "Prospective advisory synthesis requires a non-empty design intent (`--intent <TEXT>`).\n  \
                 Hint: Pass `--intent <TEXT>` or `--github-issue [<NUMBER>]`, or supply `--caseload <PATH|->` with `.intake.intent` populated."
            ),
            Self::MissingApprisal => write!(
                f,
                "Cannot execute `advise` without an upstream `.apprisal` record.\n  \
                 Hint: Run `canon-clerk advise --intent <TEXT>` directly or supply `--caseload <PATH|->` produced by `canon-clerk apprise --json`."
            ),
            Self::ValidationFailed => write!(
                f,
                "Cannot execute `advise` because candidate canon validation failed (`.validation.has_errors` is `true`).\n  \
                 Hint: Fix the reported canon syntax/schema errors via `canon-clerk validate` before re-running `advise`."
            ),
            Self::Provider(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for AdviseError {}

impl From<ProviderError> for AdviseError {
    fn from(err: ProviderError) -> Self {
        Self::Provider(err)
    }
}

/// Executes the pure `advise` generative capstone stage and populates `.advisory` on `caseload`
/// (`docs/architecture/nodes/advise.md` §3–§4).
///
/// # Errors
///
/// Returns [`AdviseError::MissingIntake`] when `.intake` is absent, [`AdviseError::MissingIntent`]
/// when `.intake.intent` is missing or blank, [`AdviseError::ValidationFailed`] when
/// `.validation.has_errors` is `true`, [`AdviseError::MissingApprisal`] when `.apprisal` is absent,
/// or [`AdviseError::Provider`] when the structured generator fails or emits an unknown `canon_path`.
pub fn execute_advise(
    options: &AdviseOptions,
    caseload: Caseload,
    workspace: &WorkspaceSnapshot,
    provider: &dyn StructuredModelProvider,
) -> Result<Caseload, AdviseError> {
    let intake = caseload.intake.as_ref().ok_or(AdviseError::MissingIntake)?;
    let intent = intake
        .intent
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(AdviseError::MissingIntent)?;
    if caseload.validation.as_ref().is_some_and(|v| v.has_errors) {
        return Err(AdviseError::ValidationFailed);
    }
    let apprisal = caseload
        .apprisal
        .as_ref()
        .ok_or(AdviseError::MissingApprisal)?;

    let inquiry_kind = caseload.screening.as_ref().map(|s| s.kind);
    let survey_files: Vec<String> = caseload
        .survey
        .as_ref()
        .map(|s| s.files.keys().cloned().collect())
        .unwrap_or_default();

    let applicable: Vec<(&String, &CanonApprisalAssessment)> = apprisal
        .assessments
        .iter()
        .filter(|(_, assessment)| assessment.apprisal_status == ApprisalStatus::Applicable)
        .collect();

    if applicable.is_empty() {
        return Ok(caseload.with_advisory(CaseloadAdvisory::empty(inquiry_kind, survey_files)));
    }

    let applicable_set: BTreeSet<String> = applicable.iter().map(|(p, _)| (*p).clone()).collect();

    let mut projected: Vec<(&String, &CanonApprisalAssessment)> = Vec::new();
    let mut pass2_baseline_set: BTreeSet<String> = BTreeSet::new();
    for &(canon_path, assessment) in &applicable {
        if assessment.salience_status == Some(SalienceStatus::Baseline) {
            pass2_baseline_set.insert(canon_path.clone());
        } else {
            projected.push((canon_path, assessment));
        }
    }

    if projected.is_empty() {
        return Ok(caseload.with_advisory(CaseloadAdvisory::all_baseline(
            inquiry_kind,
            survey_files,
            pass2_baseline_set.into_iter().collect(),
        )));
    }

    let projected_set: BTreeSet<String> = projected.iter().map(|(p, _)| (*p).clone()).collect();

    let bundle = build_advise_prompt(
        intent,
        intake,
        caseload.discovery.as_ref(),
        caseload.survey.as_ref(),
        inquiry_kind,
        &projected,
        workspace,
    );

    let (thinking_level, reasoning_budget) =
        match (options.thinking_level, options.reasoning_budget) {
            (Some(level), _) => (Some(level), None),
            (None, Some(budget)) => (None, Some(budget)),
            (None, None) => (Some(DEFAULT_ADVISE_THINKING_LEVEL), None),
        };

    let request = GenerationRequest {
        model_specifier: options.model.clone(),
        system_instruction: ADVISE_SYSTEM_INSTRUCTION.to_string(),
        user_prompt: bundle.user_prompt,
        response_schema: build_advise_schema(),
        thinking_level,
        reasoning_budget,
        timeout: options.timeout,
        call_label: Some("advise".to_string()),
    };

    let response = provider.generate_structured(&request)?;

    let advisory = decode_advisory(
        &response.payload,
        &projected_set,
        &applicable_set,
        &pass2_baseline_set,
        inquiry_kind,
        survey_files,
        bundle.grounded_references,
        bundle.omitted_references,
        &options.model,
    )?;

    Ok(caseload.with_advisory(advisory))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canon::ParseCanonOptions;
    use crate::caseload::{
        CaseloadApprisal, CaseloadIntake, CaseloadScreening, CaseloadSurvey, InquiryKind,
        SalienceScores, SalienceThresholds, ScreeningOutcome, ScreeningScores, SurveyFile,
    };
    use crate::provider::{DecisionRequest, DecisionResponse, GenerationResponse, TokenUsage};
    use serde_json::json;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    struct RecordingGenerator {
        requests: Mutex<Vec<GenerationRequest>>,
        response: Result<serde_json::Value, ProviderError>,
    }

    impl RecordingGenerator {
        fn succeeding(payload: serde_json::Value) -> Self {
            Self {
                requests: Mutex::new(Vec::new()),
                response: Ok(payload),
            }
        }

        fn captured(&self) -> Vec<GenerationRequest> {
            self.requests.lock().expect("lock requests").clone()
        }
    }

    impl StructuredModelProvider for RecordingGenerator {
        fn generate_structured(
            &self,
            request: &GenerationRequest,
        ) -> Result<GenerationResponse, ProviderError> {
            self.requests
                .lock()
                .expect("lock requests")
                .push(request.clone());
            match &self.response {
                Ok(payload) => Ok(GenerationResponse {
                    payload: payload.clone(),
                    resolved_model: "gemini-4-carbon".to_string(),
                    latency: Duration::from_millis(120),
                    usage: TokenUsage {
                        prompt_tokens: 500,
                        completion_tokens: 180,
                        reasoning_tokens: 40,
                        total_tokens: 720,
                    },
                    thoughts: vec!["Synthesizing pre-flight brief.".to_string()],
                }),
                Err(err) => Err(err.clone()),
            }
        }

        fn evaluate_decisions(
            &self,
            _request: &DecisionRequest,
        ) -> Result<DecisionResponse, ProviderError> {
            panic!("advise must not invoke evaluate_decisions")
        }
    }

    fn base_caseload(applicable_paths: &[&str]) -> Caseload {
        let mut assessments = BTreeMap::new();
        for path in applicable_paths {
            assessments.insert(
                (*path).to_string(),
                CanonApprisalAssessment::new(
                    "Applicable to planned work.",
                    0.92,
                    ApprisalStatus::Applicable,
                ),
            );
        }
        assessments.insert(
            ".canons/dismissed.canon.md".to_string(),
            CanonApprisalAssessment::new("Unrelated.", 0.08, ApprisalStatus::Dismissed),
        );
        let mut survey_files = BTreeMap::new();
        survey_files.insert(
            "Cargo.toml".to_string(),
            SurveyFile {
                content: "[package]\nname = \"canon-clerk\"\nversion = \"0.9.0\"\n".to_string(),
                chars: 46,
                original_chars: 46,
                truncated: false,
            },
        );
        Caseload::new()
            .with_intake(CaseloadIntake {
                intent: Some("Add a new --format markdown flag to advise".to_string()),
                ..CaseloadIntake::default()
            })
            .with_survey(CaseloadSurvey {
                policy_files: Vec::new(),
                max_file_chars: 4096,
                max_total_chars: 16384,
                total_chars: 46,
                files: survey_files,
                omitted: BTreeMap::new(),
            })
            .with_screening(CaseloadScreening {
                outcome: ScreeningOutcome::Eligible,
                kind: InquiryKind::ChangeProposal,
                survey_grounded: true,
                threshold: Some(0.5),
                scores: ScreeningScores {
                    good_faith: 0.98,
                    in_scope: Some(0.95),
                    actionable: 0.92,
                    bug_report: 0.05,
                    change_proposal: 0.94,
                    question: 0.06,
                },
            })
            .with_apprisal(
                CaseloadApprisal {
                    assessments,
                    ..CaseloadApprisal::default()
                }
                .with_threshold(0.5),
            )
    }

    mod short_circuits_and_grounding {
        use super::*;

        #[test]
        fn test_empty_applicable_short_circuits_with_zero_generator_calls() {
            let caseload = base_caseload(&[]);
            let provider = RecordingGenerator::succeeding(json!({}));
            let out = execute_advise(
                &AdviseOptions::default(),
                caseload,
                &WorkspaceSnapshot::new(),
                &provider,
            )
            .expect("empty applicable must succeed");

            assert!(provider.captured().is_empty());
            let adv = out.advisory.expect(".advisory attached");
            assert!(adv.is_empty_applicable());
            assert_eq!(adv.inquiry_kind, Some(InquiryKind::ChangeProposal));
            assert_eq!(adv.provenance.survey_files, vec!["Cargo.toml".to_string()]);
        }

        #[test]
        fn test_injects_survey_statutes_and_deduplicated_references_without_duplicating_survey() {
            let canon_a = "---\nreferences:\n  - \"Cargo.toml\"\n  - \"SPEC.md\"\n---\nPre-v1 refactors MUST omit backwards-compatibility shims.\n\nException: Explicit deprecation window approved.\n\nRemediation: Delete legacy shims directly.\n";
            let canon_b =
                "---\nreferences:\n  - \"SPEC.md\"\n---\nCLI flags MUST use kebab-case.\n";
            let workspace = WorkspaceSnapshot::new()
                .with_file_content("Cargo.toml", "[package]\nversion = \"0.9.0\"\n")
                .with_file_content("SPEC.md", "# Canon Clerk Spec\nAuthoritative spec text.\n")
                .with_canon_markdown(
                    canon_a,
                    &ParseCanonOptions::with_source_ref(".canons/pre-v1.canon.md"),
                )
                .with_canon_markdown(
                    canon_b,
                    &ParseCanonOptions::with_source_ref(".canons/cli-kebab.canon.md"),
                );

            let caseload =
                base_caseload(&[".canons/pre-v1.canon.md", ".canons/cli-kebab.canon.md"]);
            let provider = RecordingGenerator::succeeding(json!({
                "summary": "Pre-flight advisory for adding --format markdown.",
                "risks": [{
                    "title": "Avoid legacy format aliases",
                    "detail": "Since Cargo.toml is 0.9.0, omit backwards-compatibility shims.",
                    "canon_paths": [".canons/pre-v1.canon.md"]
                }],
                "omissions": [{
                    "title": "Update architecture spec",
                    "detail": "Document --format markdown in docs/architecture/nodes/advise.md.",
                    "artifact_paths": ["docs/architecture/nodes/advise.md"],
                    "canon_paths": [".canons/cli-kebab.canon.md"]
                }],
                "guidance": [{
                    "theme": "CLI Conventions",
                    "directives": [{
                        "guidance": "Use kebab-case for all new flags.",
                        "canon_paths": [".canons/cli-kebab.canon.md"]
                    }]
                }],
                "suppressed_baseline_canons": []
            }));

            let out = execute_advise(&AdviseOptions::default(), caseload, &workspace, &provider)
                .expect("advise should succeed");

            let reqs = provider.captured();
            assert_eq!(reqs.len(), 1);
            assert_eq!(reqs[0].thinking_level, Some(ThinkingLevel::Low));
            assert!(reqs[0].user_prompt.contains("version = \"0.9.0\""));
            assert!(reqs[0].user_prompt.contains("Authoritative spec text."));
            assert!(
                reqs[0]
                    .user_prompt
                    .contains("Delete legacy shims directly.")
            );
            assert!(
                reqs[0]
                    .user_prompt
                    .contains("Explicit deprecation window approved.")
            );
            // SPEC.md should appear once in grounded references; Cargo.toml was already in .survey.
            assert_eq!(
                reqs[0]
                    .user_prompt
                    .matches("### Reference: `SPEC.md`")
                    .count(),
                1
            );
            assert!(!reqs[0].user_prompt.contains("### Reference: `Cargo.toml`"));

            let adv = out.advisory.expect(".advisory populated");
            assert_eq!(
                adv.provenance.grounded_references,
                vec!["SPEC.md".to_string()]
            );
            assert_eq!(
                adv.provenance.cited_canons,
                vec![
                    ".canons/cli-kebab.canon.md".to_string(),
                    ".canons/pre-v1.canon.md".to_string()
                ]
            );
        }
    }

    mod schema_validation {
        use super::*;

        #[test]
        fn test_rejects_unknown_or_dismissed_canon_path_in_response() {
            let workspace = WorkspaceSnapshot::new().with_canon_markdown(
                "---\ntags: [cli]\n---\nCLI flags MUST use kebab-case.\n",
                &ParseCanonOptions::with_source_ref(".canons/cli-kebab.canon.md"),
            );
            let caseload = base_caseload(&[".canons/cli-kebab.canon.md"]);
            let provider = RecordingGenerator::succeeding(json!({
                "summary": "Brief.",
                "risks": [{
                    "title": "Hallucinated citation",
                    "detail": "Cites a dismissed canon.",
                    "canon_paths": [".canons/dismissed.canon.md"]
                }],
                "omissions": [],
                "guidance": [],
                "suppressed_baseline_canons": []
            }));

            let err = execute_advise(&AdviseOptions::default(), caseload, &workspace, &provider)
                .expect_err("must reject dismissed/unknown canon_path");
            assert!(matches!(err, AdviseError::Provider(_)));
            assert!(err.to_string().contains(".canons/dismissed.canon.md"));
        }

        fn salient_and_baseline_fixture() -> (WorkspaceSnapshot, Caseload) {
            let workspace = WorkspaceSnapshot::new()
                .with_canon_markdown(
                    "---\ntags: [cli]\n---\nCLI flags MUST use kebab-case.\n",
                    &ParseCanonOptions::with_source_ref(".canons/salient.canon.md"),
                )
                .with_canon_markdown(
                    "---\ntags: [comments]\n---\nAvoid obvious comments.\n",
                    &ParseCanonOptions::with_source_ref(".canons/baseline.canon.md"),
                )
                .with_canon_markdown(
                    "---\ntags: [docs]\n---\nKeep docs concise.\n",
                    &ParseCanonOptions::with_source_ref(".canons/extra-salient.canon.md"),
                );

            let mut assessments = BTreeMap::new();
            assessments.insert(
                ".canons/salient.canon.md".to_string(),
                CanonApprisalAssessment::new("Salient.", 0.95, ApprisalStatus::Applicable)
                    .with_salience(
                        SalienceStatus::Salient,
                        SalienceScores {
                            direct_conflict: 0.85,
                            latent_omission: 0.40,
                            design_constraint: 0.85,
                        },
                    ),
            );
            assessments.insert(
                ".canons/extra-salient.canon.md".to_string(),
                CanonApprisalAssessment::new("Extra salient.", 0.88, ApprisalStatus::Applicable)
                    .with_salience(
                        SalienceStatus::Salient,
                        SalienceScores {
                            direct_conflict: 0.10,
                            latent_omission: 0.55,
                            design_constraint: 0.70,
                        },
                    ),
            );
            assessments.insert(
                ".canons/baseline.canon.md".to_string(),
                CanonApprisalAssessment::new("Baseline.", 0.90, ApprisalStatus::Applicable)
                    .with_salience(
                        SalienceStatus::Baseline,
                        SalienceScores {
                            direct_conflict: 0.05,
                            latent_omission: 0.08,
                            design_constraint: 0.06,
                        },
                    ),
            );
            let caseload = base_caseload(&[]).with_apprisal(
                CaseloadApprisal {
                    assessments,
                    ..CaseloadApprisal::default()
                }
                .with_threshold(0.5)
                .with_salience_thresholds(SalienceThresholds {
                    direct_conflict: 0.5,
                    latent_omission: 0.5,
                    design_constraint: 0.5,
                }),
            );
            (workspace, caseload)
        }

        #[test]
        fn test_salient_only_projection_merges_pass2_baselines() {
            let (workspace, caseload) = salient_and_baseline_fixture();
            let provider = RecordingGenerator::succeeding(json!({
                "summary": "One salient CLI risk.",
                "risks": [{
                    "title": "Kebab-case flag",
                    "detail": "Use kebab-case.",
                    "canon_paths": [".canons/salient.canon.md"]
                }],
                "omissions": [],
                "guidance": [],
                "suppressed_baseline_canons": [".canons/extra-salient.canon.md"]
            }));

            let out = execute_advise(&AdviseOptions::default(), caseload, &workspace, &provider)
                .expect("salient-only advise succeeds");

            let reqs = provider.captured();
            assert_eq!(reqs.len(), 1);
            assert!(reqs[0].user_prompt.contains(".canons/salient.canon.md"));
            assert!(reqs[0].user_prompt.contains("direct_conflict: 0.85"));
            assert!(!reqs[0].user_prompt.contains(".canons/baseline.canon.md"));

            let adv = out.advisory.expect("advisory populated");
            assert_eq!(adv.provenance.applicable_canons.len(), 3);
            assert_eq!(
                adv.suppressed_baseline_canons,
                vec![
                    ".canons/baseline.canon.md".to_string(),
                    ".canons/extra-salient.canon.md".to_string()
                ]
            );
        }

        #[test]
        fn test_rejects_unprojected_pass2_baseline_canon_in_risks() {
            let (workspace, caseload) = salient_and_baseline_fixture();
            let bad_provider = RecordingGenerator::succeeding(json!({
                "summary": "Bad.",
                "risks": [{
                    "title": "Unprojected baseline",
                    "detail": "Should be rejected.",
                    "canon_paths": [".canons/baseline.canon.md"]
                }],
                "omissions": [],
                "guidance": [],
                "suppressed_baseline_canons": []
            }));
            let err = execute_advise(
                &AdviseOptions::default(),
                caseload,
                &workspace,
                &bad_provider,
            )
            .expect_err("must reject unprojected Pass-2 baseline canon");
            assert!(matches!(err, AdviseError::Provider(_)));
        }

        #[test]
        fn test_all_baseline_short_circuits_with_zero_generator_calls() {
            let mut assessments = BTreeMap::new();
            assessments.insert(
                ".canons/baseline-a.canon.md".to_string(),
                CanonApprisalAssessment::new("Baseline A.", 0.90, ApprisalStatus::Applicable)
                    .with_salience(
                        SalienceStatus::Baseline,
                        SalienceScores {
                            direct_conflict: 0.05,
                            latent_omission: 0.05,
                            design_constraint: 0.05,
                        },
                    ),
            );
            assessments.insert(
                ".canons/baseline-b.canon.md".to_string(),
                CanonApprisalAssessment::new("Baseline B.", 0.85, ApprisalStatus::Applicable)
                    .with_salience(
                        SalienceStatus::Baseline,
                        SalienceScores {
                            direct_conflict: 0.04,
                            latent_omission: 0.06,
                            design_constraint: 0.08,
                        },
                    ),
            );
            let caseload = base_caseload(&[]).with_apprisal(
                CaseloadApprisal {
                    assessments,
                    ..CaseloadApprisal::default()
                }
                .with_threshold(0.5)
                .with_salience_thresholds(SalienceThresholds {
                    direct_conflict: 0.5,
                    latent_omission: 0.5,
                    design_constraint: 0.5,
                }),
            );

            let provider = RecordingGenerator::succeeding(json!({}));
            let out = execute_advise(
                &AdviseOptions::default(),
                caseload,
                &WorkspaceSnapshot::new(),
                &provider,
            )
            .expect("all-baseline short-circuits cleanly");

            assert!(
                provider.captured().is_empty(),
                "zero generator calls on all-baseline short-circuit"
            );
            let adv = out.advisory.expect("advisory populated");
            assert!(adv.risks.is_empty());
            assert!(adv.omissions.is_empty());
            assert!(adv.guidance.is_empty());
            assert_eq!(
                adv.suppressed_baseline_canons,
                vec![
                    ".canons/baseline-a.canon.md".to_string(),
                    ".canons/baseline-b.canon.md".to_string()
                ]
            );
            assert_eq!(
                adv.provenance.applicable_canons,
                adv.suppressed_baseline_canons
            );
        }

        #[test]
        fn test_canonicalizes_omitted_canon_md_suffix_for_projected_local_canons() {
            let (workspace, caseload) = salient_and_baseline_fixture();
            let provider = RecordingGenerator::succeeding(json!({
                "summary": "Canonicalized local canon citations.",
                "risks": [{
                    "title": "Kebab-case flag",
                    "detail": "Use kebab-case.",
                    "canon_paths": [".canons/salient", ".canons/salient.canon.md"]
                }],
                "omissions": [{
                    "title": "Doc update",
                    "detail": "Update docs.",
                    "artifact_paths": ["README.md"],
                    "canon_paths": [".canons/extra-salient"]
                }],
                "guidance": [{
                    "theme": "CLI",
                    "directives": [{
                        "guidance": "Follow CLI rules.",
                        "canon_paths": [".canons/salient"]
                    }]
                }],
                "suppressed_baseline_canons": [".canons/extra-salient"]
            }));

            let out = execute_advise(&AdviseOptions::default(), caseload, &workspace, &provider)
                .expect("omitted .canon.md suffix on projected local canons must canonicalize");
            let adv = out.advisory.expect("advisory populated");
            assert_eq!(adv.risks[0].canon_paths, vec![".canons/salient.canon.md"]);
            assert_eq!(
                adv.omissions[0].canon_paths,
                vec![".canons/extra-salient.canon.md"]
            );
            assert_eq!(
                adv.guidance[0].directives[0].canon_paths,
                vec![".canons/salient.canon.md"]
            );
            assert_eq!(
                adv.suppressed_baseline_canons,
                vec![
                    ".canons/baseline.canon.md",
                    ".canons/extra-salient.canon.md"
                ]
            );
            assert_eq!(
                adv.provenance.cited_canons,
                vec![".canons/extra-salient.canon.md", ".canons/salient.canon.md"]
            );
        }

        #[test]
        fn test_rejects_omitted_canon_md_suffix_for_dismissed_and_unprojected_baseline_canons() {
            let (workspace, caseload) = salient_and_baseline_fixture();
            let baseline_provider = RecordingGenerator::succeeding(json!({
                "summary": "Bad.",
                "risks": [{
                    "title": "Unprojected baseline without suffix",
                    "detail": "Should be rejected.",
                    "canon_paths": [".canons/baseline"]
                }],
                "omissions": [],
                "guidance": [],
                "suppressed_baseline_canons": []
            }));
            let baseline_err = execute_advise(
                &AdviseOptions::default(),
                caseload,
                &workspace,
                &baseline_provider,
            )
            .expect_err("must reject suffix-stripped unprojected Pass-2 baseline canon");
            assert!(
                baseline_err
                    .to_string()
                    .contains("unprojected Pass-2 baseline")
            );

            let dismissed_caseload = base_caseload(&[".canons/cli-kebab.canon.md"]);
            let dismissed_provider = RecordingGenerator::succeeding(json!({
                "summary": "Bad.",
                "risks": [{
                    "title": "Dismissed without suffix",
                    "detail": "Should be rejected.",
                    "canon_paths": [".canons/dismissed"]
                }],
                "omissions": [],
                "guidance": [],
                "suppressed_baseline_canons": []
            }));
            let dismissed_err = execute_advise(
                &AdviseOptions::default(),
                dismissed_caseload,
                &WorkspaceSnapshot::new(),
                &dismissed_provider,
            )
            .expect_err("must reject suffix-stripped dismissed canon");
            assert!(
                dismissed_err
                    .to_string()
                    .contains("unknown or non-applicable")
            );
        }
    }
}
