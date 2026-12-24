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

//! Core domain execution engine for the `vet` Caseload DAG stage (`docs/architecture/nodes/vet.md`).

mod decision;
mod exhibit_prep;
mod prompts;
mod revet;
mod scoring;
mod slices;
mod summary;

use crate::canon::Canon;
use crate::caseload::{
    Caseload, CaseloadDiscovery, CaseloadIntake, CaseloadVetting,
    DEFAULT_GOOGLE_DISCRIMINATOR_MODEL, DEFAULT_LOCAL_DISCRIMINATOR_MODEL,
    DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL, ExhibitAssessment, normalize_vetting_score,
};
use crate::configure::is_discriminative_model;
use crate::discover::WorkspaceSnapshot;
use crate::provider::{
    DEFAULT_GENERATION_TIMEOUT, DecisionBudgetProfile, ProviderError, StructuredModelProvider,
    default_concurrency_for_model,
};
use crate::spans::DEFAULT_DIFF_HEAD_LINES;
use slices::{DiscriminativeCasePlan, build_discriminative_case_plan};
use std::fmt;
use std::time::Duration;

/// Default high-confidence prima facie direct-compliance threshold for `vet` (`docs/architecture/nodes/vet.md` §3).
pub const DEFAULT_VET_THRESHOLD: f64 = 0.80;

/// Default discriminative exception-claim escalation threshold for `vet` (`docs/architecture/nodes/vet.md` §3).
pub const DEFAULT_VET_EXCEPTION_THRESHOLD: f64 = 0.50;

/// Default conservative low-confidence governed-construct absence clearance threshold for `vet` (`docs/architecture/nodes/vet.md` §3).
pub const DEFAULT_VET_CONSTRUCT_PRESENT_THRESHOLD: f64 = 0.20;

/// Default strict high-confidence statute-aware exception-satisfaction clearance threshold for `vet` (`docs/architecture/nodes/vet.md` §3).
pub const DEFAULT_VET_EXCEPTION_SATISFIED_THRESHOLD: f64 = 0.90;

/// Default conservative low-confidence diff-unaffected clearance threshold for `vet` (`docs/architecture/nodes/vet.md` §3).
pub const DEFAULT_VET_DIFF_TRIGGERED_THRESHOLD: f64 = 0.20;

/// Default context-enriched re-vet promotion threshold for `vet` (`docs/architecture/nodes/vet.md` §3).
pub const DEFAULT_VET_EVIDENCE_SUFFICIENT_THRESHOLD: f64 = 0.50;

/// Default maximum concurrent in-flight per-case vetting calls during `vet`.
pub const DEFAULT_VET_MAX_CONCURRENT_CALLS: usize = 4;

/// Environment variable name for overriding `--vet-threshold` (`docs/architecture/nodes/vet.md` §5).
pub const ENV_VET_THRESHOLD: &str = "CANON_CLERK_VET_THRESHOLD";

/// Environment variable name for overriding `--vet-concurrency` (`docs/architecture/nodes/vet.md` §5).
pub const ENV_VET_CONCURRENCY: &str = "CANON_CLERK_VET_CONCURRENCY";

/// Domain input parameters for executing the `vet` pipeline stage.
#[derive(Debug, Clone, PartialEq)]
pub struct VetOptions {
    /// Resolved discriminative `<provider>:<model>` specifier for `vet` (defaults to [`DEFAULT_GOOGLE_DISCRIMINATOR_MODEL`]).
    pub model: String,
    /// Prima facie direct-compliance score threshold in `[0.0, 1.0]` (defaults to [`DEFAULT_VET_THRESHOLD`]).
    pub threshold: f64,
    /// Discriminative exception-claim escalation threshold in `[0.0, 1.0]` (defaults to [`DEFAULT_VET_EXCEPTION_THRESHOLD`]).
    pub exception_threshold: f64,
    /// Discriminative governed-construct absence clearance threshold in `[0.0, 1.0]` (defaults to [`DEFAULT_VET_CONSTRUCT_PRESENT_THRESHOLD`]).
    pub construct_present_threshold: f64,
    /// Statute-aware exception-satisfaction clearance threshold in `[0.0, 1.0]` (defaults to [`DEFAULT_VET_EXCEPTION_SATISFIED_THRESHOLD`]).
    pub exception_satisfied_threshold: f64,
    /// Discriminative diff-unaffected clearance threshold in `[0.0, 1.0]` (defaults to [`DEFAULT_VET_DIFF_TRIGGERED_THRESHOLD`]).
    pub diff_triggered_threshold: f64,
    /// Discriminative context-enriched re-vet promotion threshold in `[0.0, 1.0]` (defaults to [`DEFAULT_VET_EVIDENCE_SUFFICIENT_THRESHOLD`]).
    pub evidence_sufficient_threshold: f64,
    /// Per-request timeout ceiling (defaults to [`DEFAULT_GENERATION_TIMEOUT`]).
    pub timeout: Duration,
    /// Optional maximum concurrent in-flight per-case vetting calls (`>= 1`; defaults to [`DEFAULT_VET_MAX_CONCURRENT_CALLS`]).
    pub max_concurrent_calls: Option<usize>,
    /// Post-image head-context line budget for modified diff exhibits (`0` disables; defaults to [`DEFAULT_DIFF_HEAD_LINES`]).
    pub diff_head_lines: usize,
}

impl Default for VetOptions {
    fn default() -> Self {
        Self {
            model: DEFAULT_GOOGLE_DISCRIMINATOR_MODEL.to_string(),
            threshold: DEFAULT_VET_THRESHOLD,
            exception_threshold: DEFAULT_VET_EXCEPTION_THRESHOLD,
            construct_present_threshold: DEFAULT_VET_CONSTRUCT_PRESENT_THRESHOLD,
            exception_satisfied_threshold: DEFAULT_VET_EXCEPTION_SATISFIED_THRESHOLD,
            diff_triggered_threshold: DEFAULT_VET_DIFF_TRIGGERED_THRESHOLD,
            evidence_sufficient_threshold: DEFAULT_VET_EVIDENCE_SUFFICIENT_THRESHOLD,
            timeout: DEFAULT_GENERATION_TIMEOUT,
            max_concurrent_calls: None,
            diff_head_lines: DEFAULT_DIFF_HEAD_LINES,
        }
    }
}

/// Domain errors produced during `vet` execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VetError {
    /// Configured threshold is non-finite or outside `[0.0, 1.0]`.
    InvalidThreshold { detail: String },
    /// Configured `max_concurrent_calls` is zero (`0`).
    InvalidConcurrency { detail: String },
    /// Case-or-Controversy violation: `.intake` is missing from the incoming `Caseload`.
    MissingIntake,
    /// Prerequisite `.discovery` namespace is missing from the incoming `Caseload`.
    MissingDiscovery,
    /// Upstream `.validation` recorded one or more candidate canon lint errors.
    ValidationFailed,
    /// Direct prerequisite `.evidence` namespace is missing from the incoming `Caseload`.
    MissingEvidence,
    /// A generative model was configured on `vet` instead of a discriminative `Noul` model.
    UnsupportedGenerativeModel { specifier: String },
    /// An active canon listed in `.evidence.active_cases` is absent from the workspace snapshot.
    MissingActiveCanon { canon_ref: String },
    /// Model provider returned a transport, HTTP, block, or schema decoding error.
    Provider(ProviderError),
}

impl fmt::Display for VetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidThreshold { detail } => write!(
                f,
                "Invalid vet threshold: {detail}.\n  \
                 Hint: Pass a finite threshold in `[0.0, 1.0]` via `--vet-threshold <FLOAT>` \
                 or `{ENV_VET_THRESHOLD}` (default: `{DEFAULT_VET_THRESHOLD:.2}`)."
            ),
            Self::InvalidConcurrency { detail } => write!(
                f,
                "Invalid vet concurrency limit: {detail}.\n  \
                 Hint: Pass a positive integer (`>= 1`) via `--vet-concurrency <COUNT>` \
                 or `{ENV_VET_CONCURRENCY}` (default: `{DEFAULT_VET_MAX_CONCURRENT_CALLS}`)."
            ),
            Self::MissingIntake => write!(
                f,
                "Prima facie compliance vetting (`vet`) requires an underlying filing in `.intake` (Case-or-Controversy invariant).\n  \
                 Hint: Pipe a diff (`--diff -`), specify target paths (`src/...`, `-`, `--all-targets`), \
                 or pass `--caseload <PATH|->` with `.intake` populated."
            ),
            Self::MissingDiscovery => write!(
                f,
                "Prima facie compliance vetting (`vet`) requires a resolved `.discovery` namespace.\n  \
                 Hint: Run `canon-clerk discover` first or invoke `canon-clerk vet` with a filing source."
            ),
            Self::ValidationFailed => write!(
                f,
                "Cannot execute `vet` because one or more candidate canons failed static validation.\n  \
                 Hint: Run `canon-clerk validate` to inspect and repair malformed candidate canons."
            ),
            Self::MissingEvidence => write!(
                f,
                "Prima facie compliance vetting (`vet`) requires a resolved `.evidence` namespace from `admit`.\n  \
                 Hint: Run `canon-clerk admit` first or invoke `canon-clerk vet` directly to execute screening upstream."
            ),
            Self::UnsupportedGenerativeModel { specifier } => write!(
                f,
                "Generative model `{specifier}` cannot be used for `vet` \
                 (`vet` requires a discriminative `Noul` decision model).\n  \
                 Hint: Configure a discriminator on `--vet-model` such as `{DEFAULT_GOOGLE_DISCRIMINATOR_MODEL}` \
                 (Google Decisions), `{DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL}` (TypeSafe Jev), \
                 or `{DEFAULT_LOCAL_DISCRIMINATOR_MODEL}` (local `/v1/systemone`)."
            ),
            Self::MissingActiveCanon { canon_ref } => write!(
                f,
                "Active case canon `{canon_ref}` referenced in `.evidence.active_cases` was not found in the workspace snapshot.\n  \
                 Hint: Re-run `canon-clerk admit` or `canon-clerk vet` against the current workspace."
            ),
            Self::Provider(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for VetError {}

impl From<ProviderError> for VetError {
    fn from(err: ProviderError) -> Self {
        Self::Provider(err)
    }
}

struct PreparedVettingCase<'a> {
    canon_ref: String,
    canon: &'a Canon,
    admitted_exhibits: Vec<&'a ExhibitAssessment>,
    discriminative_plan: DiscriminativeCasePlan,
}

struct ValidatedVetThresholds {
    threshold: f64,
    exception_threshold: f64,
    construct_present_threshold: f64,
    exception_satisfied_threshold: f64,
    diff_triggered_threshold: f64,
    evidence_sufficient_threshold: f64,
}

fn validate_vet_options(options: &VetOptions) -> Result<ValidatedVetThresholds, VetError> {
    let threshold = normalize_vetting_score(options.threshold)
        .map_err(|detail| VetError::InvalidThreshold { detail })?;
    let exception_threshold = normalize_vetting_score(options.exception_threshold)
        .map_err(|detail| VetError::InvalidThreshold { detail })?;
    let construct_present_threshold = normalize_vetting_score(options.construct_present_threshold)
        .map_err(|detail| VetError::InvalidThreshold { detail })?;
    let exception_satisfied_threshold =
        normalize_vetting_score(options.exception_satisfied_threshold)
            .map_err(|detail| VetError::InvalidThreshold { detail })?;
    let diff_triggered_threshold = normalize_vetting_score(options.diff_triggered_threshold)
        .map_err(|detail| VetError::InvalidThreshold { detail })?;
    let evidence_sufficient_threshold =
        normalize_vetting_score(options.evidence_sufficient_threshold)
            .map_err(|detail| VetError::InvalidThreshold { detail })?;
    if options.max_concurrent_calls == Some(0) {
        return Err(VetError::InvalidConcurrency {
            detail: format!(
                "max_concurrent_calls must be at least 1, got 0 (see `{ENV_VET_CONCURRENCY}`)"
            ),
        });
    }
    Ok(ValidatedVetThresholds {
        threshold,
        exception_threshold,
        construct_present_threshold,
        exception_satisfied_threshold,
        diff_triggered_threshold,
        evidence_sufficient_threshold,
    })
}

fn attach_vet_thresholds(
    vetting: CaseloadVetting,
    thresholds: &ValidatedVetThresholds,
) -> CaseloadVetting {
    vetting
        .with_threshold(thresholds.threshold)
        .with_exception_threshold(thresholds.exception_threshold)
        .with_construct_present_threshold(thresholds.construct_present_threshold)
        .with_exception_satisfied_threshold(thresholds.exception_satisfied_threshold)
        .with_diff_triggered_threshold(thresholds.diff_triggered_threshold)
        .with_evidence_sufficient_threshold(thresholds.evidence_sufficient_threshold)
}

/// Executes the pure `vet` domain stage against an in-memory [`WorkspaceSnapshot`] and
/// hexagonal [`StructuredModelProvider`] (`docs/architecture/nodes/vet.md` §4).
pub fn execute_vet(
    options: &VetOptions,
    caseload: Caseload,
    workspace: &WorkspaceSnapshot,
    provider: &dyn StructuredModelProvider,
) -> Result<Caseload, VetError> {
    let thresholds = validate_vet_options(options)?;

    if caseload.vetting.is_some() {
        return Ok(caseload);
    }

    let intake = caseload.intake.as_ref().ok_or(VetError::MissingIntake)?;
    let discovery = caseload
        .discovery
        .as_ref()
        .ok_or(VetError::MissingDiscovery)?;

    if caseload
        .validation
        .as_ref()
        .is_some_and(|val| val.has_errors)
    {
        return Err(VetError::ValidationFailed);
    }

    let evidence = caseload
        .evidence
        .as_ref()
        .ok_or(VetError::MissingEvidence)?;
    if evidence.active_cases.is_empty() {
        return Ok(caseload.with_vetting(attach_vet_thresholds(
            CaseloadVetting::default(),
            &thresholds,
        )));
    }

    let mut active_entries = Vec::new();
    for canon_ref in &evidence.active_cases {
        let canon =
            workspace
                .canons
                .get(canon_ref)
                .ok_or_else(|| VetError::MissingActiveCanon {
                    canon_ref: canon_ref.clone(),
                })?;
        let admitted = evidence.admitted_exhibits_for(canon_ref);
        if !admitted.is_empty() {
            active_entries.push((canon_ref.clone(), canon, admitted));
        }
    }

    if active_entries.is_empty() {
        return Ok(caseload.with_vetting(attach_vet_thresholds(
            CaseloadVetting::default(),
            &thresholds,
        )));
    }

    if !is_discriminative_model(&options.model) {
        return Err(VetError::UnsupportedGenerativeModel {
            specifier: options.model.clone(),
        });
    }
    let prepared_cases = prepare_vetting_cases(
        active_entries,
        &options.model,
        intake,
        discovery,
        workspace,
        options.diff_head_lines,
    );

    let concurrency_limit = options.max_concurrent_calls.unwrap_or_else(|| {
        default_concurrency_for_model(&options.model, DEFAULT_VET_MAX_CONCURRENT_CALLS)
    });

    let cases = decision::execute_discriminative_vetting(
        &prepared_cases,
        &decision::DiscriminativeVetParams {
            vet_model: &options.model,
            threshold: thresholds.threshold,
            exception_threshold: thresholds.exception_threshold,
            construct_present_threshold: thresholds.construct_present_threshold,
            exception_satisfied_threshold: thresholds.exception_satisfied_threshold,
            diff_triggered_threshold: thresholds.diff_triggered_threshold,
            evidence_sufficient_threshold: thresholds.evidence_sufficient_threshold,
            concurrency_limit,
            timeout: options.timeout,
            intake,
            discovery,
            workspace,
        },
        provider,
    )?;

    Ok(caseload.with_vetting(attach_vet_thresholds(
        CaseloadVetting::from_cases(cases),
        &thresholds,
    )))
}

fn prepare_vetting_cases<'a>(
    active_entries: Vec<(String, &'a Canon, Vec<&'a ExhibitAssessment>)>,
    vet_model: &str,
    intake: &CaseloadIntake,
    discovery: &CaseloadDiscovery,
    workspace: &WorkspaceSnapshot,
    diff_head_lines: usize,
) -> Vec<PreparedVettingCase<'a>> {
    let profile = DecisionBudgetProfile::for_model(vet_model);
    active_entries
        .into_iter()
        .map(|(canon_ref, canon, admitted)| {
            let discriminative_plan = build_discriminative_case_plan(
                &canon_ref,
                canon,
                &admitted,
                intake,
                discovery,
                workspace,
                profile,
                diff_head_lines,
            );
            PreparedVettingCase {
                canon_ref,
                canon,
                admitted_exhibits: admitted,
                discriminative_plan,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canon::ParseCanonOptions;
    use crate::caseload::{
        AdmissibilityStatus, CanonDocketAssessment, CaseloadDiscovery, CaseloadDocket,
        CaseloadEvidence, CaseloadIntake, CaseloadValidation, ColorabilityStatus,
        DEFAULT_GOOGLE_GENERATOR_MODEL, DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL, DiscoveryMode,
        ExhibitAssessment, FileArtifact, FileChangeStatus, VettingStatus,
    };
    use crate::provider::{
        DecisionRequest, DecisionResponse, GenerationRequest, GenerationResponse, TokenUsage,
    };
    use serde_json::Value;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    struct MockVetProvider {
        decision_scores: BTreeMap<String, f64>,
        question_scores: BTreeMap<String, f64>,
        max_tokens_trigger: Option<String>,
        structured_routes: BTreeMap<String, Value>,
        decision_requests: Mutex<Vec<DecisionRequest>>,
        structured_requests: Mutex<Vec<GenerationRequest>>,
    }

    impl MockVetProvider {
        fn empty() -> Self {
            Self {
                decision_scores: BTreeMap::new(),
                question_scores: BTreeMap::new(),
                max_tokens_trigger: None,
                structured_routes: BTreeMap::new(),
                decision_requests: Mutex::new(Vec::new()),
                structured_requests: Mutex::new(Vec::new()),
            }
        }
    }

    impl StructuredModelProvider for MockVetProvider {
        fn generate_structured(
            &self,
            request: &GenerationRequest,
        ) -> Result<GenerationResponse, ProviderError> {
            self.structured_requests
                .lock()
                .expect("lock")
                .push(request.clone());
            for (needle, payload) in &self.structured_routes {
                if request.user_prompt.contains(needle) {
                    return Ok(GenerationResponse {
                        payload: payload.clone(),
                        resolved_model: "gemini-2.5-flash-lite".to_string(),
                        latency: std::time::Duration::from_millis(110),
                        usage: TokenUsage {
                            prompt_tokens: 200,
                            completion_tokens: 30,
                            reasoning_tokens: 0,
                            total_tokens: 230,
                        },
                        thoughts: Vec::new(),
                    });
                }
            }
            Err(ProviderError::SchemaDecode {
                model_specifier: request.model_specifier.clone(),
                message: "no route".to_string(),
            })
        }

        fn evaluate_decisions(
            &self,
            request: &DecisionRequest,
        ) -> Result<DecisionResponse, ProviderError> {
            self.decision_requests
                .lock()
                .expect("lock")
                .push(request.clone());
            if let Some(ref trigger) = self.max_tokens_trigger
                && request.state.contains(trigger)
            {
                return Err(ProviderError::HttpStatus {
                    model_specifier: request.model_specifier.clone(),
                    status_code: 400,
                    detail: "max_tokens_exceeded".to_string(),
                    diagnostic: "HTTP 400 max_tokens_exceeded".to_string(),
                });
            }
            let default_score = self
                .decision_scores
                .iter()
                .find(|(k, _)| request.state.contains(k.as_str()))
                .map(|(_, s)| *s)
                .unwrap_or(0.95);
            let mut scores = BTreeMap::new();
            for key in request.questions.keys() {
                let fallback = if key == "claims_exception"
                    || key.starts_with("file_exception:")
                    || key.starts_with("span_exception:")
                    || key.starts_with("exception_satisfied:")
                    || key.starts_with("file_exception_satisfied:")
                {
                    0.05
                } else if key == "governed_construct_present"
                    || key.starts_with("file_construct_present:")
                    || key == "diff_triggered"
                    || key.starts_with("file_diff_triggered:")
                    || key == "evidence_sufficient"
                {
                    0.95
                } else {
                    default_score
                };
                let s = self.question_scores.get(key).copied().unwrap_or(fallback);
                scores.insert(key.clone(), s);
            }
            Ok(DecisionResponse {
                scores,
                resolved_model: "jev-1.14.0".to_string(),
                latency: std::time::Duration::from_millis(85),
                usage: TokenUsage {
                    prompt_tokens: 180,
                    completion_tokens: 0,
                    reasoning_tokens: 0,
                    total_tokens: 180,
                },
            })
        }
    }

    fn sample_fixture() -> (WorkspaceSnapshot, Caseload) {
        let clean_ref = ".canons/cli/clean-rule.md";
        let contested_ref = ".canons/cli/contested-rule.md";
        let ws = WorkspaceSnapshot::new()
            .with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - allow: \"src/cli/**\"\ntags:\n  - cli\n---\nCLI flags MUST use kebab-case.\n",
                &ParseCanonOptions::with_source_ref(clean_ref),
            )
            .with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - allow: \"src/cli/**\"\ntags:\n  - cli\n---\nCLI errors MUST suggest remediations.\n",
                &ParseCanonOptions::with_source_ref(contested_ref),
            );
        let diffs = BTreeMap::from([(
            "src/cli/app.rs".to_string(),
            FileArtifact {
                path: "src/cli/app.rs".to_string(),
                previous_path: None,
                status: FileChangeStatus::Modified,
                lines_added: 1,
                lines_deleted: 0,
                patch: Some("@@ -1,1 +1,2 @@\n+// flag\n".to_string()),
                patch_omission_reason: None,
                content: None,
                content_omission_reason: None,
            },
        )]);
        let docket_cases = BTreeMap::from([
            (
                clean_ref.to_string(),
                CanonDocketAssessment {
                    colorability_summary: "ok".to_string(),
                    colorability_score: 0.9,
                    colorability_status: ColorabilityStatus::Docketed,
                },
            ),
            (
                contested_ref.to_string(),
                CanonDocketAssessment {
                    colorability_summary: "ok".to_string(),
                    colorability_score: 0.9,
                    colorability_status: ColorabilityStatus::Docketed,
                },
            ),
        ]);
        let item = ExhibitAssessment {
            file_path: "src/cli/app.rs".to_string(),
            admissibility_summary: "relevant".to_string(),
            admissibility_score: 0.92,
            admissibility_status: AdmissibilityStatus::Admitted,
            chunks: Vec::new(),
        };
        let exhibits = BTreeMap::from([
            (clean_ref.to_string(), vec![item.clone()]),
            (contested_ref.to_string(), vec![item]),
        ]);
        let caseload = Caseload::new()
            .with_intake(CaseloadIntake {
                diffs,
                ..CaseloadIntake::default()
            })
            .with_discovery(CaseloadDiscovery {
                mode: DiscoveryMode::Triggered,
                candidate_canons: vec![clean_ref.to_string(), contested_ref.to_string()],
                ..CaseloadDiscovery::default()
            })
            .with_validation(CaseloadValidation::default())
            .with_docket(CaseloadDocket::from_cases(docket_cases))
            .with_evidence(CaseloadEvidence::from_exhibits(exhibits));
        (ws, caseload)
    }

    mod guards_and_short_circuits {
        use super::*;

        #[test]
        fn test_empty_evidence_short_circuits_without_config_or_provider_calls() {
            let (ws, mut caseload) = sample_fixture();
            caseload.evidence = Some(CaseloadEvidence::default());
            let provider = MockVetProvider::empty();

            let out = execute_vet(&VetOptions::default(), caseload, &ws, &provider)
                .expect("empty active_cases short-circuits");
            assert!(provider.decision_requests.lock().unwrap().is_empty());
            let vetting = out.vetting.expect("vetting attached");
            assert!(vetting.is_all_vetted());
            assert!(vetting.cases.is_empty());
        }

        #[test]
        fn test_validates_options_prerequisites_and_fast_forwards_populated_vetting() {
            let (ws, _) = sample_fixture();
            let provider = MockVetProvider::empty();
            assert!(matches!(
                execute_vet(
                    &VetOptions {
                        threshold: 1.5,
                        ..VetOptions::default()
                    },
                    Caseload::new(),
                    &ws,
                    &provider
                )
                .unwrap_err(),
                VetError::InvalidThreshold { .. }
            ));
            assert!(matches!(
                execute_vet(
                    &VetOptions {
                        max_concurrent_calls: Some(0),
                        ..VetOptions::default()
                    },
                    Caseload::new(),
                    &ws,
                    &provider
                )
                .unwrap_err(),
                VetError::InvalidConcurrency { .. }
            ));
            assert_eq!(
                execute_vet(&VetOptions::default(), Caseload::new(), &ws, &provider).unwrap_err(),
                VetError::MissingIntake
            );

            let pre = Caseload::new().with_vetting(CaseloadVetting::default());
            let ff = execute_vet(&VetOptions::default(), pre.clone(), &ws, &provider).expect("ff");
            assert_eq!(ff, pre);
        }
    }

    mod discriminative_and_generative_vetting {
        use super::*;

        #[test]
        fn test_discriminative_jev_vetting_partitions_vetted_and_contested_at_080() {
            let (ws, caseload) = sample_fixture();
            let mut provider = MockVetProvider::empty();
            provider
                .decision_scores
                .insert(".canons/cli/clean-rule.md".to_string(), 0.94);
            provider
                .decision_scores
                .insert(".canons/cli/contested-rule.md".to_string(), 0.65);

            let out = execute_vet(
                &VetOptions {
                    model: DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL.to_string(),
                    max_concurrent_calls: Some(2),
                    ..VetOptions::default()
                },
                caseload,
                &ws,
                &provider,
            )
            .expect("jev vet");
            let vetting = out.vetting.expect("vetting");
            assert_eq!(
                vetting.vetted_cases,
                vec![".canons/cli/clean-rule.md".to_string()]
            );
            assert_eq!(
                vetting.contested_cases,
                vec![".canons/cli/contested-rule.md".to_string()]
            );
            assert_eq!(
                vetting.cases[".canons/cli/contested-rule.md"].vetting_status,
                VettingStatus::Contested
            );
            assert!(provider.structured_requests.lock().unwrap().is_empty());
        }

        fn multi_slice_fixture(canon_ref: &str) -> (WorkspaceSnapshot, Caseload) {
            let ws = WorkspaceSnapshot::new()
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: \"src/**\"\nreferences:\n  - \"README.md\"\n---\nDeveloped features MUST be reflected in README.md.\n",
                    &ParseCanonOptions::with_source_ref(canon_ref),
                )
                .with_file_content("README.md", "# Project\n");
            let mut diffs = BTreeMap::from([(
                "README.md".to_string(),
                FileArtifact {
                    path: "README.md".to_string(),
                    previous_path: None,
                    status: FileChangeStatus::Modified,
                    lines_added: 2,
                    lines_deleted: 0,
                    patch: Some("@@ -1,1 +1,3 @@\n+PINNED_README_DIFF_SENTINEL\n".to_string()),
                    patch_omission_reason: None,
                    content: None,
                    content_omission_reason: None,
                },
            )]);
            let mut admitted_items = vec![ExhibitAssessment {
                file_path: "README.md".to_string(),
                admissibility_summary: "companion doc".to_string(),
                admissibility_score: 0.96,
                admissibility_status: AdmissibilityStatus::Admitted,
                chunks: Vec::new(),
            }];
            let big_body: String = (1..=350)
                .map(|ln| format!("+pub fn generated_item_{ln}() -> usize {{ {ln} }}\n"))
                .collect();
            for idx in 1..=6 {
                let path = format!("src/mod_{idx}.rs");
                let marker = if idx == 5 {
                    "// SLICE_VIOLATION_MARKER\n"
                } else {
                    ""
                };
                diffs.insert(
                    path.clone(),
                    FileArtifact {
                        path: path.clone(),
                        previous_path: None,
                        status: FileChangeStatus::Added,
                        lines_added: 351,
                        lines_deleted: 0,
                        patch: Some(format!("@@ -0,0 +1,351 @@\n+{marker}{big_body}")),
                        patch_omission_reason: None,
                        content: None,
                        content_omission_reason: None,
                    },
                );
                admitted_items.push(ExhibitAssessment {
                    file_path: path,
                    admissibility_summary: "domain module".to_string(),
                    admissibility_score: 0.90,
                    admissibility_status: AdmissibilityStatus::Admitted,
                    chunks: Vec::new(),
                });
            }
            let caseload = Caseload::new()
                .with_intake(CaseloadIntake {
                    diffs,
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery {
                    mode: DiscoveryMode::Triggered,
                    candidate_canons: vec![canon_ref.to_string()],
                    ..CaseloadDiscovery::default()
                })
                .with_validation(CaseloadValidation::default())
                .with_docket(CaseloadDocket::from_cases(BTreeMap::from([(
                    canon_ref.to_string(),
                    CanonDocketAssessment {
                        colorability_summary: "docketed".to_string(),
                        colorability_score: 0.95,
                        colorability_status: ColorabilityStatus::Docketed,
                    },
                )])))
                .with_evidence(CaseloadEvidence::from_exhibits(BTreeMap::from([(
                    canon_ref.to_string(),
                    admitted_items,
                )])));
            (ws, caseload)
        }

        #[test]
        fn test_multi_slice_discriminative_vetting_pins_admitted_references_and_takes_min_score() {
            let canon_ref = ".canons/readme/broad-rule.md";
            let (ws, caseload) = multi_slice_fixture(canon_ref);

            let mut clean_provider = MockVetProvider::empty();
            clean_provider
                .decision_scores
                .insert("SLICE_VIOLATION_MARKER".to_string(), 0.88);
            let jev_opts = VetOptions {
                model: DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL.to_string(),
                ..VetOptions::default()
            };
            let vetted_out = execute_vet(&jev_opts, caseload.clone(), &ws, &clean_provider)
                .expect("multi-slice clean vet");
            let reqs = clean_provider.decision_requests.lock().unwrap();
            assert!(reqs.len() >= 2, "expected multiple context-budgeted slices");
            assert!(
                reqs.iter().all(|r| {
                    r.state.contains("src/mod_1.rs")
                        && r.state.contains("src/mod_6.rs")
                        && r.state.contains("PINNED_README_DIFF_SENTINEL")
                }),
                "every slice must carry the full path manifest and pinned reference diffs"
            );
            let clean_assessment = &vetted_out.vetting.unwrap().cases[canon_ref];
            assert_eq!(clean_assessment.vetting_status, VettingStatus::Vetted);
            assert!((clean_assessment.vetting_score - 0.88).abs() < 1e-9);
            assert!(clean_assessment.vetting_summary.contains("across"));
            assert!(clean_assessment.contested_exhibits.is_empty());

            let mut failing_provider = MockVetProvider::empty();
            failing_provider
                .decision_scores
                .insert("SLICE_VIOLATION_MARKER".to_string(), 0.22);
            let contested_out = execute_vet(&jev_opts, caseload.clone(), &ws, &failing_provider)
                .expect("multi-slice contested vet");
            let contested_assessment = &contested_out.vetting.unwrap().cases[canon_ref];
            assert_eq!(
                contested_assessment.vetting_status,
                VettingStatus::Contested
            );
            assert!((contested_assessment.vetting_score - 0.22).abs() < 1e-9);
            assert!(
                !contested_assessment.contested_exhibits.is_empty()
                    && contested_assessment
                        .contested_exhibits
                        .contains(&"src/mod_5.rs".to_string())
                    && !contested_assessment
                        .contested_exhibits
                        .contains(&"src/mod_1.rs".to_string())
                    && !contested_assessment
                        .contested_exhibits
                        .contains(&"README.md".to_string()),
                "partially contested multi-slice vet must record strictly the failing slice's exhibits, got {:?}",
                contested_assessment.contested_exhibits
            );

            let mut all_failing_provider = MockVetProvider::empty();
            all_failing_provider
                .decision_scores
                .insert("PINNED_README_DIFF_SENTINEL".to_string(), 0.15);
            let all_failed_out = execute_vet(&jev_opts, caseload, &ws, &all_failing_provider)
                .expect("all slices contested vet");
            let all_failed_assessment = &all_failed_out.vetting.unwrap().cases[canon_ref];
            assert_eq!(
                all_failed_assessment.vetting_status,
                VettingStatus::Contested
            );
            assert!(
                all_failed_assessment.contested_exhibits.is_empty(),
                "when zero slices clear threshold, contested_exhibits must remain empty"
            );
        }

        #[test]
        fn test_max_tokens_exceeded_binds_case_over_as_contested_without_aborting_siblings() {
            let (ws, caseload) = sample_fixture();
            let mut provider = MockVetProvider::empty();
            provider.max_tokens_trigger = Some(".canons/cli/contested-rule.md".to_string());

            let out = execute_vet(
                &VetOptions {
                    model: DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL.to_string(),
                    ..VetOptions::default()
                },
                caseload,
                &ws,
                &provider,
            )
            .expect("oversized case falls back to contested without aborting");
            let vetting = out.vetting.expect("vetting");
            assert_eq!(
                vetting.vetted_cases,
                vec![".canons/cli/clean-rule.md".to_string()]
            );
            assert_eq!(
                vetting.contested_cases,
                vec![".canons/cli/contested-rule.md".to_string()]
            );
            assert_eq!(
                vetting.cases[".canons/cli/contested-rule.md"].vetting_score,
                0.0
            );
        }

        #[test]
        fn test_generative_model_on_vet_fails_fast_with_actionable_guidance() {
            let (ws, caseload) = sample_fixture();
            let provider = MockVetProvider::empty();

            let err = execute_vet(
                &VetOptions {
                    model: DEFAULT_GOOGLE_GENERATOR_MODEL.to_string(),
                    ..VetOptions::default()
                },
                caseload,
                &ws,
                &provider,
            )
            .expect_err("generator model on vet must be rejected");
            assert!(matches!(err, VetError::UnsupportedGenerativeModel { .. }));
            let msg = err.to_string();
            assert!(msg.contains("google:gemini-decision-2"));
            assert!(msg.contains("typesafe:jev-latest"));
            assert!(msg.contains("local:kev-4b"));
            assert!(provider.structured_requests.lock().unwrap().is_empty());
            assert!(provider.decision_requests.lock().unwrap().is_empty());
        }

        #[test]
        fn test_default_gemini_decision_model_executes_discriminative_noul_vetting() {
            let (ws, caseload) = sample_fixture();
            let mut provider = MockVetProvider::empty();
            provider
                .decision_scores
                .insert(".canons/cli/clean-rule.md".to_string(), 0.96);
            provider
                .decision_scores
                .insert(".canons/cli/contested-rule.md".to_string(), 0.08);

            let out = execute_vet(&VetOptions::default(), caseload, &ws, &provider)
                .expect("gemini-decision-1 discriminative vet");
            assert!(
                provider.structured_requests.lock().unwrap().is_empty(),
                "default gemini-decision-1 must not call generate_structured"
            );
            assert_eq!(provider.decision_requests.lock().unwrap().len(), 2);

            let vetting = out.vetting.expect("vetting");
            assert_eq!(
                vetting.vetted_cases,
                vec![".canons/cli/clean-rule.md".to_string()]
            );
            assert_eq!(
                vetting.contested_cases,
                vec![".canons/cli/contested-rule.md".to_string()]
            );
        }

        fn span_localization_fixture(canon_ref: &str) -> (WorkspaceSnapshot, Caseload) {
            let mut big_file = String::from("use std::io;\n\n");
            for i in 1..=3 {
                big_file.push_str(&format!("fn section_{i}() {{\n"));
                for j in 1..=45 {
                    big_file.push_str(&format!("    let v_{i}_{j} = {j};\n"));
                }
                big_file.push_str("}\n\n");
            }
            let ws = WorkspaceSnapshot::new()
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: \"src/**\"\n---\nProduction code MUST NOT call unwrap.\n",
                    &ParseCanonOptions::with_source_ref(canon_ref),
                )
                .with_file_content("src/big.rs", &big_file)
                .with_file_content("src/clean.rs", "pub fn ok() -> usize { 1 }\n");

            let exhibits = BTreeMap::from([(
                canon_ref.to_string(),
                vec![
                    ExhibitAssessment {
                        file_path: "src/big.rs".to_string(),
                        admissibility_summary: "big file".to_string(),
                        admissibility_score: 0.95,
                        admissibility_status: AdmissibilityStatus::Admitted,
                        chunks: Vec::new(),
                    },
                    ExhibitAssessment {
                        file_path: "src/clean.rs".to_string(),
                        admissibility_summary: "clean file".to_string(),
                        admissibility_score: 0.95,
                        admissibility_status: AdmissibilityStatus::Admitted,
                        chunks: Vec::new(),
                    },
                ],
            )]);
            let caseload = Caseload::new()
                .with_intake(CaseloadIntake {
                    target_paths: vec!["src/big.rs".to_string(), "src/clean.rs".to_string()],
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery {
                    mode: DiscoveryMode::Triggered,
                    candidate_canons: vec![canon_ref.to_string()],
                    ..CaseloadDiscovery::default()
                })
                .with_validation(CaseloadValidation::default())
                .with_docket(CaseloadDocket::from_cases(BTreeMap::from([(
                    canon_ref.to_string(),
                    CanonDocketAssessment {
                        colorability_summary: "docketed".to_string(),
                        colorability_score: 0.95,
                        colorability_status: ColorabilityStatus::Docketed,
                    },
                )])))
                .with_evidence(CaseloadEvidence::from_exhibits(exhibits));
            (ws, caseload)
        }

        #[test]
        fn test_single_pass_span_localization_records_spans_and_prunes_clean_files() {
            let canon_ref = ".canons/core/no-unwrap.md";
            let (ws, caseload) = span_localization_fixture(canon_ref);

            let mut tier1 = MockVetProvider::empty();
            tier1.question_scores.insert("compliant".to_string(), 0.25);
            tier1
                .question_scores
                .insert("file:src/big.rs".to_string(), 0.22);
            tier1
                .question_scores
                .insert("file:src/clean.rs".to_string(), 0.96);
            tier1.question_scores.insert("span:S2".to_string(), 0.14);

            let out =
                execute_vet(&VetOptions::default(), caseload, &ws, &tier1).expect("tier 1 vet");
            let reqs = tier1.decision_requests.lock().unwrap();
            assert_eq!(
                reqs.len(),
                1,
                "whole + files + spans packed in 1 forward pass"
            );
            assert!(reqs[0].state.contains("=== [SPAN S2: src/big.rs"));
            assert!(reqs[0].questions.contains_key("file:src/big.rs"));
            assert!(reqs[0].questions.contains_key("span:S2"));

            let assessment = &out.vetting.unwrap().cases[canon_ref];
            assert_eq!(assessment.vetting_status, VettingStatus::Contested);
            assert_eq!(
                assessment.contested_exhibits,
                vec!["src/big.rs".to_string()]
            );
            assert_eq!(assessment.contested_spans.len(), 1);
            assert_eq!(assessment.contested_spans[0].path, "src/big.rs");
            assert!((assessment.contested_spans[0].score - 0.14).abs() < 1e-9);
        }

        #[test]
        fn test_three_tier_fail_safe_fallback_handles_washout_and_omission_canons() {
            let canon_ref = ".canons/core/no-unwrap.md";
            let (ws, caseload) = span_localization_fixture(canon_ref);

            // Tier 2 (Jev washout): file_score < threshold and 0 hot spans -> keep full file, empty spans
            let mut tier2 = MockVetProvider::empty();
            tier2.question_scores.insert("compliant".to_string(), 0.30);
            tier2
                .question_scores
                .insert("file:src/big.rs".to_string(), 0.30);
            tier2
                .question_scores
                .insert("file:src/clean.rs".to_string(), 0.95);
            let out2 = execute_vet(&VetOptions::default(), caseload.clone(), &ws, &tier2)
                .expect("tier 2 vet");
            let a2 = &out2.vetting.unwrap().cases[canon_ref];
            assert_eq!(a2.vetting_status, VettingStatus::Contested);
            assert_eq!(a2.contested_exhibits, vec!["src/big.rs".to_string()]);
            assert!(a2.contested_spans.is_empty());

            // Tier 3 (omission canon): whole_score < threshold and 0 files/spans < threshold -> full slice fallback
            let mut tier3 = MockVetProvider::empty();
            tier3.question_scores.insert("compliant".to_string(), 0.20);
            let out3 =
                execute_vet(&VetOptions::default(), caseload, &ws, &tier3).expect("tier 3 vet");
            let a3 = &out3.vetting.unwrap().cases[canon_ref];
            assert_eq!(a3.vetting_status, VettingStatus::Contested);
            assert!(a3.contested_exhibits.is_empty());
            assert!(a3.contested_spans.is_empty());
        }

        #[test]
        fn test_adaptive_span_fallback_avoids_multibatch_when_span_count_exceeds_noul_cap() {
            let canon_ref = ".canons/core/no-unwrap.md";
            // Build 8 compact multi-span files (~6+ spans each -> >48 total nouls on typesafe:jev-*,
            // while remaining well under the 64k char single-slice window).
            let mut single_file = String::new();
            for s in 1..=7 {
                single_file.push_str(&format!("fn s{s}() {{\n"));
                for line in 1..=28 {
                    single_file.push_str(&format!("    let x = {line};\n"));
                }
                single_file.push_str("}\n\n");
            }

            let mut ws = WorkspaceSnapshot::new().with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - allow: \"src/**\"\n---\nProduction code MUST NOT call unwrap.\n",
                &ParseCanonOptions::with_source_ref(canon_ref),
            );
            let mut target_paths = Vec::new();
            let mut exhibits_vec = Vec::new();
            for idx in 0..8 {
                let path = format!("src/mod_{idx}.rs");
                ws = ws.with_file_content(&path, &single_file);
                target_paths.push(path.clone());
                exhibits_vec.push(ExhibitAssessment {
                    file_path: path,
                    admissibility_summary: "admitted".to_string(),
                    admissibility_score: 0.95,
                    admissibility_status: AdmissibilityStatus::Admitted,
                    chunks: Vec::new(),
                });
            }

            let caseload = Caseload::new()
                .with_intake(CaseloadIntake {
                    target_paths,
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery {
                    mode: DiscoveryMode::Triggered,
                    candidate_canons: vec![canon_ref.to_string()],
                    ..CaseloadDiscovery::default()
                })
                .with_validation(CaseloadValidation::default())
                .with_docket(CaseloadDocket::from_cases(BTreeMap::from([(
                    canon_ref.to_string(),
                    CanonDocketAssessment {
                        colorability_summary: "docketed".to_string(),
                        colorability_score: 0.95,
                        colorability_status: ColorabilityStatus::Docketed,
                    },
                )])))
                .with_evidence(CaseloadEvidence::from_exhibits(BTreeMap::from([(
                    canon_ref.to_string(),
                    exhibits_vec,
                )])));

            let mut provider = MockVetProvider::empty();
            provider
                .question_scores
                .insert("compliant".to_string(), 0.25);
            provider
                .question_scores
                .insert("file:src/mod_2.rs".to_string(), 0.18);

            let out = execute_vet(
                &VetOptions {
                    model: DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL.to_string(),
                    ..VetOptions::default()
                },
                caseload,
                &ws,
                &provider,
            )
            .expect("adaptive noul-cap fallback vet");
            let reqs = provider.decision_requests.lock().unwrap();
            assert_eq!(
                reqs.len(),
                1,
                "span overflow must fall back to a single file-level batch instead of multi-batch re-transmission"
            );
            assert!(
                !reqs[0].state.contains("=== [SPAN "),
                "fallback slice must omit lexical span fences from state"
            );
            assert!(
                !reqs[0].questions.keys().any(|k| k.starts_with("span:")),
                "fallback slice must not emit per-span Noul questions"
            );
            assert_eq!(
                reqs[0].questions.len(),
                3 * (1 + 8) + 1,
                "fallback slice must retain whole-slice + per-file Noul questions"
            );

            let assessment = &out.vetting.unwrap().cases[canon_ref];
            assert_eq!(assessment.vetting_status, VettingStatus::Contested);
            assert_eq!(
                assessment.contested_exhibits,
                vec!["src/mod_2.rs".to_string()],
                "file-level contested_exhibits pruning must remain intact on fallback"
            );
            assert!(assessment.contested_spans.is_empty());
        }

        #[test]
        fn test_adaptive_span_fallback_avoids_multibatch_when_span_questions_exceed_char_budget() {
            let canon_ref = ".canons/core/no-unwrap.md";
            // Build a single near-full file with 15 spans (1 + 2 + 15 = 18 <= 48 max_nouls_per_call
            // on typesafe:jev-*), sized so fenced state + 18 questions exceeds max_batch_chars (64k)
            // while unfenced file-level vetting (1 + 2 questions) fits in a single batch.
            let padding = "x".repeat(100);
            let mut near_cap = String::new();
            for s in 1..=15 {
                near_cap.push_str(&format!("fn sec_{s}() {{\n"));
                for line in 1..=28 {
                    near_cap.push_str(&format!("    let _v_{line} = \"{padding}\";\n"));
                }
                near_cap.push_str("}\n\n");
            }

            let ws = WorkspaceSnapshot::new()
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: \"src/**\"\n---\nProduction code MUST NOT call unwrap.\n",
                    &ParseCanonOptions::with_source_ref(canon_ref),
                )
                .with_file_content("src/near_cap.rs", &near_cap)
                .with_file_content("src/clean.rs", "pub fn ok() -> usize { 1 }\n");

            let caseload = Caseload::new()
                .with_intake(CaseloadIntake {
                    target_paths: vec!["src/near_cap.rs".to_string(), "src/clean.rs".to_string()],
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery {
                    mode: DiscoveryMode::Triggered,
                    candidate_canons: vec![canon_ref.to_string()],
                    ..CaseloadDiscovery::default()
                })
                .with_validation(CaseloadValidation::default())
                .with_docket(CaseloadDocket::from_cases(BTreeMap::from([(
                    canon_ref.to_string(),
                    CanonDocketAssessment {
                        colorability_summary: "docketed".to_string(),
                        colorability_score: 0.95,
                        colorability_status: ColorabilityStatus::Docketed,
                    },
                )])))
                .with_evidence(CaseloadEvidence::from_exhibits(BTreeMap::from([(
                    canon_ref.to_string(),
                    vec![
                        ExhibitAssessment {
                            file_path: "src/near_cap.rs".to_string(),
                            admissibility_summary: "near cap".to_string(),
                            admissibility_score: 0.95,
                            admissibility_status: AdmissibilityStatus::Admitted,
                            chunks: Vec::new(),
                        },
                        ExhibitAssessment {
                            file_path: "src/clean.rs".to_string(),
                            admissibility_summary: "clean".to_string(),
                            admissibility_score: 0.95,
                            admissibility_status: AdmissibilityStatus::Admitted,
                            chunks: Vec::new(),
                        },
                    ],
                )])));

            let mut provider = MockVetProvider::empty();
            provider
                .question_scores
                .insert("compliant".to_string(), 0.25);
            provider
                .question_scores
                .insert("file:src/near_cap.rs".to_string(), 0.20);
            provider
                .question_scores
                .insert("file:src/clean.rs".to_string(), 0.96);

            let out = execute_vet(
                &VetOptions {
                    model: DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL.to_string(),
                    ..VetOptions::default()
                },
                caseload,
                &ws,
                &provider,
            )
            .expect("adaptive char-budget fallback vet");
            let reqs = provider.decision_requests.lock().unwrap();
            assert_eq!(
                reqs.len(),
                1,
                "char-budget span overflow must fall back to a single unfenced file-level batch"
            );
            assert!(
                !reqs[0].state.contains("=== [SPAN "),
                "char-budget fallback slice must omit lexical span fences"
            );
            assert!(
                !reqs[0]
                    .questions
                    .keys()
                    .any(|k| k.starts_with("span:") || k.starts_with("span_exception:")),
                "char-budget fallback slice must not emit per-span Noul questions"
            );
            assert_eq!(reqs[0].questions.len(), 3 * (1 + 2) + 1);

            let assessment = &out.vetting.unwrap().cases[canon_ref];
            assert_eq!(assessment.vetting_status, VettingStatus::Contested);
            assert_eq!(
                assessment.contested_exhibits,
                vec!["src/near_cap.rs".to_string()]
            );
            assert!(assessment.contested_spans.is_empty());
        }

        #[test]
        fn test_bifurcated_exception_claim_contests_high_direct_compliance_and_localizes_span() {
            let canon_ref = ".canons/architecture/no-reinvent.md";
            let mut clock_src = String::new();
            for i in 1..=14 {
                clock_src.push_str(&format!(
                    "pub fn helper_{i}(x: u64) -> u64 {{ x.saturating_add({i}) }}\n\n"
                ));
            }
            clock_src.push_str(
                "/// Architectural Exception (no-reinvent): approved.\n\
                 pub fn bespoke_calendar(days: i64) -> i64 { days + 719_468 }\n",
            );

            let ws = WorkspaceSnapshot::new()
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: \"src/**\"\n---\nReinventing standard solutions is forbidden.\n",
                    &ParseCanonOptions::with_source_ref(canon_ref),
                )
                .with_file_content("src/clock.rs", &clock_src)
                .with_file_content("src/clean.rs", "pub fn ok() -> usize { 1 }\n");

            let caseload = Caseload::new()
                .with_intake(CaseloadIntake {
                    target_paths: vec!["src/clock.rs".to_string(), "src/clean.rs".to_string()],
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery {
                    mode: DiscoveryMode::Triggered,
                    candidate_canons: vec![canon_ref.to_string()],
                    ..CaseloadDiscovery::default()
                })
                .with_validation(CaseloadValidation::default())
                .with_docket(CaseloadDocket::from_cases(BTreeMap::from([(
                    canon_ref.to_string(),
                    CanonDocketAssessment {
                        colorability_summary: "docketed".to_string(),
                        colorability_score: 0.95,
                        colorability_status: ColorabilityStatus::Docketed,
                    },
                )])))
                .with_evidence(CaseloadEvidence::from_exhibits(BTreeMap::from([(
                    canon_ref.to_string(),
                    vec![
                        ExhibitAssessment {
                            file_path: "src/clock.rs".to_string(),
                            admissibility_summary: "clock".to_string(),
                            admissibility_score: 0.95,
                            admissibility_status: AdmissibilityStatus::Admitted,
                            chunks: Vec::new(),
                        },
                        ExhibitAssessment {
                            file_path: "src/clean.rs".to_string(),
                            admissibility_summary: "clean".to_string(),
                            admissibility_score: 0.95,
                            admissibility_status: AdmissibilityStatus::Admitted,
                            chunks: Vec::new(),
                        },
                    ],
                )])));

            // Simulate the exact #405 inline-waiver failure mode: direct compliance is falsely
            // biased to >= 0.90, while `claims_exception` fires on `src/clock.rs` (span S1).
            let mut provider = MockVetProvider::empty();
            provider.decision_scores.insert(canon_ref.to_string(), 0.94);
            provider
                .question_scores
                .insert("claims_exception".to_string(), 0.96);
            provider
                .question_scores
                .insert("file_exception:src/clock.rs".to_string(), 0.97);
            provider
                .question_scores
                .insert("file_exception:src/clean.rs".to_string(), 0.04);

            let out = execute_vet(&VetOptions::default(), caseload, &ws, &provider)
                .expect("bifurcated vet");
            let assessment = &out.vetting.expect("vetting").cases[canon_ref];
            assert_eq!(
                assessment.vetting_status,
                VettingStatus::Contested,
                "high claims_exception must contest the case even when direct compliance >= threshold"
            );
            assert!((assessment.vetting_score - 0.94).abs() < 1e-9);
            assert_eq!(assessment.exception_claim_score, Some(0.97));
            assert_eq!(
                assessment.contested_exhibits,
                vec!["src/clock.rs".to_string()],
                "clean sibling file with low exception_claim must still be pruned"
            );
        }

        #[test]
        fn test_missing_exception_claim_noul_fails_closed() {
            struct DirectOnlyProvider;
            impl StructuredModelProvider for DirectOnlyProvider {
                fn generate_structured(
                    &self,
                    _request: &GenerationRequest,
                ) -> Result<GenerationResponse, ProviderError> {
                    unreachable!("discriminative vet must not call generate_structured")
                }

                fn evaluate_decisions(
                    &self,
                    _request: &DecisionRequest,
                ) -> Result<DecisionResponse, ProviderError> {
                    Ok(DecisionResponse {
                        scores: BTreeMap::from([("compliant".to_string(), 0.99)]),
                        resolved_model: "gemini-decision-1".to_string(),
                        latency: std::time::Duration::from_millis(20),
                        usage: TokenUsage::default(),
                    })
                }
            }

            let (ws, caseload) = sample_fixture();
            let err = execute_vet(&VetOptions::default(), caseload, &ws, &DirectOnlyProvider)
                .expect_err("missing claims_exception must fail closed");
            assert!(matches!(
                err,
                VetError::Provider(ProviderError::SchemaDecode { .. })
            ));
        }

        #[test]
        fn test_construct_absent_clears_case_even_with_low_direct_and_high_exception_claim() {
            let canon_ref = ".canons/cli/stage-qualified-flags.md";
            let ws = WorkspaceSnapshot::new()
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: \"src/**\"\n---\nStage-specific CLI flags MUST be stage-qualified.\n",
                    &ParseCanonOptions::with_source_ref(canon_ref),
                )
                .with_file_content("src/cli/sort.rs", "pub enum SortOrder { Canon, ScoreAsc }\n");

            let caseload = Caseload::new()
                .with_intake(CaseloadIntake {
                    target_paths: vec!["src/cli/sort.rs".to_string()],
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery {
                    mode: DiscoveryMode::Triggered,
                    candidate_canons: vec![canon_ref.to_string()],
                    ..CaseloadDiscovery::default()
                })
                .with_validation(CaseloadValidation::default())
                .with_docket(CaseloadDocket::from_cases(BTreeMap::from([(
                    canon_ref.to_string(),
                    CanonDocketAssessment {
                        colorability_summary: "docketed".to_string(),
                        colorability_score: 0.90,
                        colorability_status: ColorabilityStatus::Docketed,
                    },
                )])))
                .with_evidence(CaseloadEvidence::from_exhibits(BTreeMap::from([(
                    canon_ref.to_string(),
                    vec![ExhibitAssessment {
                        file_path: "src/cli/sort.rs".to_string(),
                        admissibility_summary: "admitted".to_string(),
                        admissibility_score: 0.85,
                        admissibility_status: AdmissibilityStatus::Admitted,
                        chunks: Vec::new(),
                    }],
                )])));

            let mut provider = MockVetProvider::empty();
            provider
                .decision_scores
                .insert(canon_ref.to_string(), 0.103);
            provider
                .question_scores
                .insert("claims_exception".to_string(), 0.787);
            provider
                .question_scores
                .insert("file_exception:src/cli/sort.rs".to_string(), 0.787);
            provider
                .question_scores
                .insert("governed_construct_present".to_string(), 0.08);
            provider
                .question_scores
                .insert("file_construct_present:src/cli/sort.rs".to_string(), 0.08);

            let out = execute_vet(&VetOptions::default(), caseload, &ws, &provider)
                .expect("construct-absent vet");
            let reqs = provider.decision_requests.lock().unwrap();
            assert_eq!(reqs.len(), 1);
            assert!(
                !reqs[0]
                    .questions
                    .keys()
                    .any(|k| k.contains("exception_satisfied")),
                "zero-exception canon must omit exception_satisfied nouls"
            );

            let vetting = out.vetting.expect("vetting");
            assert_eq!(
                vetting.construct_present_threshold,
                Some(DEFAULT_VET_CONSTRUCT_PRESENT_THRESHOLD)
            );
            assert_eq!(
                vetting.exception_satisfied_threshold,
                Some(DEFAULT_VET_EXCEPTION_SATISFIED_THRESHOLD)
            );
            let assessment = &vetting.cases[canon_ref];
            assert_eq!(assessment.vetting_status, VettingStatus::Vetted);
            assert_eq!(assessment.construct_present_score, Some(0.08));
            assert_eq!(assessment.exception_satisfied_score, None);
            assert!(
                assessment
                    .vetting_summary
                    .contains("governed construct absent"),
                "summary must surface construct-absence provenance: {}",
                assessment.vetting_summary
            );
        }

        #[test]
        fn test_zero_exception_canon_hard_disables_exception_satisfied_even_if_provider_injects_score()
         {
            struct RogueExceptionScoreProvider;
            impl StructuredModelProvider for RogueExceptionScoreProvider {
                fn generate_structured(
                    &self,
                    _request: &GenerationRequest,
                ) -> Result<GenerationResponse, ProviderError> {
                    unreachable!("discriminative vet must not call generate_structured")
                }

                fn evaluate_decisions(
                    &self,
                    request: &DecisionRequest,
                ) -> Result<DecisionResponse, ProviderError> {
                    assert!(
                        !request
                            .questions
                            .keys()
                            .any(|k| k.contains("exception_satisfied")),
                        "zero-exception canon must never request exception_satisfied nouls"
                    );
                    let mut scores = BTreeMap::new();
                    for key in request.questions.keys() {
                        let val = if key == "claims_exception"
                            || key.starts_with("file_exception:")
                            || key.starts_with("span_exception:")
                        {
                            0.85
                        } else {
                            0.92
                        };
                        scores.insert(key.clone(), val);
                    }
                    // Inject an unsolicited high exception_satisfied score to verify hard-disabling.
                    scores.insert("exception_satisfied:0".to_string(), 0.99);
                    Ok(DecisionResponse {
                        scores,
                        resolved_model: "gemini-decision-2".to_string(),
                        latency: std::time::Duration::from_millis(12),
                        usage: TokenUsage::default(),
                    })
                }
            }

            let (ws, caseload) = sample_fixture();
            let out = execute_vet(
                &VetOptions::default(),
                caseload,
                &ws,
                &RogueExceptionScoreProvider,
            )
            .expect("zero-exception hardened vet");
            let vetting = out.vetting.expect("vetting");
            for assessment in vetting.cases.values() {
                assert_eq!(assessment.vetting_status, VettingStatus::Contested);
                assert_eq!(assessment.exception_satisfied_score, None);
            }
        }

        #[test]
        fn test_statute_aware_per_clause_exception_satisfied_takes_max_and_enforces_high_bar() {
            let canon_ref = ".canons/docs/no-unverified-constants.md";
            let canon_md = "\
---\n\
trigger-policy-chain:\n\
  - allow: \"docs/**\"\n\
---\n\
Architecture docs MUST NOT embed unverified numeric constants.\n\n\
Exception: Constants MAY appear in a generated parity-tested table.\n\n\
Exception: Well-known protocol constants (such as HTTP 400 or exit code 2) MAY be cited directly.\n";

            let ws = WorkspaceSnapshot::new()
                .with_canon_markdown(canon_md, &ParseCanonOptions::with_source_ref(canon_ref))
                .with_file_content(
                    "docs/architecture/vet.md",
                    "HTTP 400 fails fast with exit code 2.\n",
                );

            let make_caseload = || {
                Caseload::new()
                    .with_intake(CaseloadIntake {
                        target_paths: vec!["docs/architecture/vet.md".to_string()],
                        ..CaseloadIntake::default()
                    })
                    .with_discovery(CaseloadDiscovery {
                        mode: DiscoveryMode::Triggered,
                        candidate_canons: vec![canon_ref.to_string()],
                        ..CaseloadDiscovery::default()
                    })
                    .with_validation(CaseloadValidation::default())
                    .with_docket(CaseloadDocket::from_cases(BTreeMap::from([(
                        canon_ref.to_string(),
                        CanonDocketAssessment {
                            colorability_summary: "docketed".to_string(),
                            colorability_score: 0.95,
                            colorability_status: ColorabilityStatus::Docketed,
                        },
                    )])))
                    .with_evidence(CaseloadEvidence::from_exhibits(BTreeMap::from([(
                        canon_ref.to_string(),
                        vec![ExhibitAssessment {
                            file_path: "docs/architecture/vet.md".to_string(),
                            admissibility_summary: "admitted".to_string(),
                            admissibility_score: 0.95,
                            admissibility_status: AdmissibilityStatus::Admitted,
                            chunks: Vec::new(),
                        }],
                    )])))
            };

            // Case A: Clause #2 clears at 0.94 >= 0.90 while Clause #1 is 0.12 -> Vetted via max.
            let mut provider = MockVetProvider::empty();
            provider.decision_scores.insert(canon_ref.to_string(), 0.20);
            provider
                .question_scores
                .insert("claims_exception".to_string(), 0.88);
            provider
                .question_scores
                .insert("file_exception:docs/architecture/vet.md".to_string(), 0.88);
            provider
                .question_scores
                .insert("exception_satisfied:0".to_string(), 0.12);
            provider
                .question_scores
                .insert("exception_satisfied:1".to_string(), 0.94);
            provider.question_scores.insert(
                "file_exception_satisfied:0:docs/architecture/vet.md".to_string(),
                0.12,
            );
            provider.question_scores.insert(
                "file_exception_satisfied:1:docs/architecture/vet.md".to_string(),
                0.94,
            );

            let out = execute_vet(&VetOptions::default(), make_caseload(), &ws, &provider)
                .expect("per-clause exception vet");
            let reqs = provider.decision_requests.lock().unwrap();
            assert!(
                reqs[0].questions["exception_satisfied:0"]
                    .contains("generated parity-tested table")
            );
            assert!(reqs[0].questions["exception_satisfied:1"].contains("HTTP 400 or exit code 2"));
            assert!(
                !reqs[0]
                    .questions
                    .keys()
                    .any(|k| k.starts_with("span_exception_satisfied")),
                "per-clause exception_satisfied must not be emitted at span granularity"
            );

            let assessment = &out.vetting.expect("vetting").cases[canon_ref];
            assert_eq!(assessment.vetting_status, VettingStatus::Vetted);
            assert_eq!(assessment.exception_satisfied_score, Some(0.94));
            assert!(
                assessment
                    .vetting_summary
                    .contains("Exception #2 satisfied"),
                "summary must identify the winning exception clause: {}",
                assessment.vetting_summary
            );

            // Case B: Max clause score 0.85 < 0.90 -> remains Contested.
            let mut below_bar = MockVetProvider::empty();
            below_bar
                .decision_scores
                .insert(canon_ref.to_string(), 0.20);
            below_bar
                .question_scores
                .insert("claims_exception".to_string(), 0.88);
            below_bar
                .question_scores
                .insert("file_exception:docs/architecture/vet.md".to_string(), 0.88);
            below_bar
                .question_scores
                .insert("exception_satisfied:0".to_string(), 0.12);
            below_bar
                .question_scores
                .insert("exception_satisfied:1".to_string(), 0.85);
            below_bar.question_scores.insert(
                "file_exception_satisfied:0:docs/architecture/vet.md".to_string(),
                0.12,
            );
            below_bar.question_scores.insert(
                "file_exception_satisfied:1:docs/architecture/vet.md".to_string(),
                0.85,
            );

            let contested_out =
                execute_vet(&VetOptions::default(), make_caseload(), &ws, &below_bar)
                    .expect("below-bar exception vet");
            let contested = &contested_out.vetting.expect("vetting").cases[canon_ref];
            assert_eq!(contested.vetting_status, VettingStatus::Contested);
            assert_eq!(contested.exception_satisfied_score, Some(0.85));
        }

        #[test]
        fn test_per_file_construct_absent_and_exception_satisfied_prune_clean_files() {
            let canon_ref = ".canons/core/no-unwrap.md";
            let canon_md = "\
---\n\
trigger-policy-chain:\n\
  - allow: \"src/**\"\n\
---\n\
Production code MUST NOT call unwrap.\n\n\
Exception: Test modules annotated with `#[cfg(test)]` MAY call unwrap.\n";

            let ws = WorkspaceSnapshot::new()
                .with_canon_markdown(canon_md, &ParseCanonOptions::with_source_ref(canon_ref))
                .with_file_content("src/absent.rs", "pub const VERSION: &str = \"1\";\n")
                .with_file_content(
                    "src/excused.rs",
                    "#[cfg(test)] mod tests { fn t() { Some(1).unwrap(); } }\n",
                )
                .with_file_content("src/violator.rs", "pub fn bad() { Some(1).unwrap(); }\n");

            let caseload = Caseload::new()
                .with_intake(CaseloadIntake {
                    target_paths: vec![
                        "src/absent.rs".to_string(),
                        "src/excused.rs".to_string(),
                        "src/violator.rs".to_string(),
                    ],
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery {
                    mode: DiscoveryMode::Triggered,
                    candidate_canons: vec![canon_ref.to_string()],
                    ..CaseloadDiscovery::default()
                })
                .with_validation(CaseloadValidation::default())
                .with_docket(CaseloadDocket::from_cases(BTreeMap::from([(
                    canon_ref.to_string(),
                    CanonDocketAssessment {
                        colorability_summary: "docketed".to_string(),
                        colorability_score: 0.95,
                        colorability_status: ColorabilityStatus::Docketed,
                    },
                )])))
                .with_evidence(CaseloadEvidence::from_exhibits(BTreeMap::from([(
                    canon_ref.to_string(),
                    vec![
                        ExhibitAssessment {
                            file_path: "src/absent.rs".to_string(),
                            admissibility_summary: "admitted".to_string(),
                            admissibility_score: 0.90,
                            admissibility_status: AdmissibilityStatus::Admitted,
                            chunks: Vec::new(),
                        },
                        ExhibitAssessment {
                            file_path: "src/excused.rs".to_string(),
                            admissibility_summary: "admitted".to_string(),
                            admissibility_score: 0.90,
                            admissibility_status: AdmissibilityStatus::Admitted,
                            chunks: Vec::new(),
                        },
                        ExhibitAssessment {
                            file_path: "src/violator.rs".to_string(),
                            admissibility_summary: "admitted".to_string(),
                            admissibility_score: 0.95,
                            admissibility_status: AdmissibilityStatus::Admitted,
                            chunks: Vec::new(),
                        },
                    ],
                )])));

            let mut provider = MockVetProvider::empty();
            provider.decision_scores.insert(canon_ref.to_string(), 0.15);
            provider
                .question_scores
                .insert("file_construct_present:src/absent.rs".to_string(), 0.05);
            provider.question_scores.insert(
                "file_exception_satisfied:0:src/excused.rs".to_string(),
                0.95,
            );
            provider
                .question_scores
                .insert("file:src/violator.rs".to_string(), 0.12);

            let out = execute_vet(&VetOptions::default(), caseload, &ws, &provider)
                .expect("per-file pruning vet");
            let assessment = &out.vetting.expect("vetting").cases[canon_ref];
            assert_eq!(assessment.vetting_status, VettingStatus::Contested);
            assert_eq!(
                assessment.contested_exhibits,
                vec!["src/violator.rs".to_string()],
                "construct-absent and exception-satisfied files must be pruned from contested_exhibits"
            );
            assert_eq!(assessment.exhibit_scores.len(), 3);
            assert_eq!(
                assessment.exhibit_scores["src/absent.rs"].construct_present_score,
                Some(0.05)
            );
            assert_eq!(
                assessment.exhibit_scores["src/excused.rs"].exception_satisfied_score,
                Some(0.95)
            );
            assert!(
                (assessment.exhibit_scores["src/violator.rs"].vetting_score - 0.12).abs() < 1e-9
            );
        }

        #[test]
        fn test_multi_slice_exception_satisfied_does_not_mask_unexcused_violation_in_other_slice() {
            let canon_ref = ".canons/core/no-unwrap.md";
            let canon_md = "\
---\n\
trigger-policy-chain:\n\
  - allow: \"src/**\"\n\
---\n\
Production code MUST NOT call unwrap.\n\n\
Exception: Test modules annotated with `#[cfg(test)]` MAY call unwrap.\n";

            // Size two files so `typesafe:jev-*` (64k batch budget) splits them into 2 slices.
            let pad = "a".repeat(38_000);
            let slice_a = format!("pub fn bad() {{ let _s = \"{pad}\"; Some(1).unwrap(); }}\n");
            let slice_b = format!(
                "#[cfg(test)] mod tests {{ fn ok() {{ let _s = \"{pad}\"; Some(1).unwrap(); }} }}\n"
            );

            let ws = WorkspaceSnapshot::new()
                .with_canon_markdown(canon_md, &ParseCanonOptions::with_source_ref(canon_ref))
                .with_file_content("src/slice_a.rs", &slice_a)
                .with_file_content("src/slice_b.rs", &slice_b);

            let caseload = Caseload::new()
                .with_intake(CaseloadIntake {
                    target_paths: vec!["src/slice_a.rs".to_string(), "src/slice_b.rs".to_string()],
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery {
                    mode: DiscoveryMode::Triggered,
                    candidate_canons: vec![canon_ref.to_string()],
                    ..CaseloadDiscovery::default()
                })
                .with_validation(CaseloadValidation::default())
                .with_docket(CaseloadDocket::from_cases(BTreeMap::from([(
                    canon_ref.to_string(),
                    CanonDocketAssessment {
                        colorability_summary: "docketed".to_string(),
                        colorability_score: 0.95,
                        colorability_status: ColorabilityStatus::Docketed,
                    },
                )])))
                .with_evidence(CaseloadEvidence::from_exhibits(BTreeMap::from([(
                    canon_ref.to_string(),
                    vec![
                        ExhibitAssessment {
                            file_path: "src/slice_a.rs".to_string(),
                            admissibility_summary: "slice a".to_string(),
                            admissibility_score: 0.95,
                            admissibility_status: AdmissibilityStatus::Admitted,
                            chunks: Vec::new(),
                        },
                        ExhibitAssessment {
                            file_path: "src/slice_b.rs".to_string(),
                            admissibility_summary: "slice b".to_string(),
                            admissibility_score: 0.95,
                            admissibility_status: AdmissibilityStatus::Admitted,
                            chunks: Vec::new(),
                        },
                    ],
                )])));

            struct TwoSliceExceptionProvider;
            impl StructuredModelProvider for TwoSliceExceptionProvider {
                fn generate_structured(
                    &self,
                    _request: &GenerationRequest,
                ) -> Result<GenerationResponse, ProviderError> {
                    unreachable!("discriminative vet must not call generate_structured")
                }

                fn evaluate_decisions(
                    &self,
                    request: &DecisionRequest,
                ) -> Result<DecisionResponse, ProviderError> {
                    let is_slice_b = request.state.contains("src/slice_b.rs")
                        && !request.state.contains("pub fn bad()");
                    let mut scores = BTreeMap::new();
                    for key in request.questions.keys() {
                        let val = if key == "governed_construct_present"
                            || key.starts_with("file_construct_present:")
                            || key == "diff_triggered"
                            || key.starts_with("file_diff_triggered:")
                            || key == "evidence_sufficient"
                        {
                            0.95
                        } else if key == "claims_exception"
                            || key.starts_with("file_exception:")
                            || key.starts_with("span_exception:")
                        {
                            if is_slice_b { 0.90 } else { 0.05 }
                        } else if key.starts_with("exception_satisfied:")
                            || key.starts_with("file_exception_satisfied:")
                        {
                            if is_slice_b { 0.96 } else { 0.08 }
                        } else if is_slice_b {
                            0.25
                        } else {
                            0.15
                        };
                        scores.insert(key.clone(), val);
                    }
                    Ok(DecisionResponse {
                        scores,
                        resolved_model: "jev-2-flash".to_string(),
                        latency: std::time::Duration::from_millis(15),
                        usage: TokenUsage::default(),
                    })
                }
            }

            let out = execute_vet(
                &VetOptions {
                    model: DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL.to_string(),
                    ..VetOptions::default()
                },
                caseload,
                &ws,
                &TwoSliceExceptionProvider,
            )
            .expect("multi-slice non-masking vet");
            let assessment = &out.vetting.expect("vetting").cases[canon_ref];
            assert_eq!(
                assessment.vetting_status,
                VettingStatus::Contested,
                "verified exception in slice 2 must not mask unexcused violation in slice 1"
            );
            assert_eq!(assessment.exception_satisfied_score, Some(0.08));
            assert_eq!(
                assessment.contested_exhibits,
                vec!["src/slice_a.rs".to_string()],
                "slice 2 cleared via verified exception so only slice 1 remains contested"
            );
        }
    }

    mod diff_triggered_gating {
        use super::*;

        #[test]
        fn test_diff_triggered_clears_preexisting_issue_on_diff_filings() {
            let (ws, diff_caseload) = sample_fixture();

            struct DiffUnaffectedProvider;
            impl StructuredModelProvider for DiffUnaffectedProvider {
                fn generate_structured(
                    &self,
                    _: &GenerationRequest,
                ) -> Result<GenerationResponse, ProviderError> {
                    unreachable!()
                }
                fn evaluate_decisions(
                    &self,
                    request: &DecisionRequest,
                ) -> Result<DecisionResponse, ProviderError> {
                    assert!(request.questions.contains_key("diff_triggered"));
                    assert!(request.questions.contains_key("evidence_sufficient"));
                    let mut scores = BTreeMap::new();
                    for key in request.questions.keys() {
                        let val = if key == "governed_construct_present"
                            || key.starts_with("file_construct_present:")
                            || key == "evidence_sufficient"
                        {
                            0.95
                        } else if key == "diff_triggered" || key.starts_with("file_diff_triggered:")
                        {
                            0.07
                        } else if key == "claims_exception"
                            || key.starts_with("file_exception:")
                            || key.starts_with("span_exception:")
                        {
                            0.04
                        } else {
                            0.18
                        };
                        scores.insert(key.clone(), val);
                    }
                    Ok(DecisionResponse {
                        scores,
                        resolved_model: "gemini-decision-2".to_string(),
                        latency: std::time::Duration::from_millis(10),
                        usage: TokenUsage::default(),
                    })
                }
            }

            let out = execute_vet(
                &VetOptions::default(),
                diff_caseload,
                &ws,
                &DiffUnaffectedProvider,
            )
            .expect("diff-unaffected vet");
            let vetting = out.vetting.expect("vetting");
            assert!(vetting.contested_cases.is_empty());
            let case = &vetting.cases[".canons/cli/contested-rule.md"];
            assert_eq!(case.vetting_status, VettingStatus::Vetted);
            assert_eq!(case.diff_triggered_score, Some(0.07));
            assert_eq!(case.evidence_sufficient_score, Some(0.95));
            assert_eq!(case.revet_outcome, None);
            assert!(case.vetting_summary.contains("diff unaffected"));
        }

        #[test]
        fn test_snapshot_filing_omits_diff_triggered_and_skips_revet_noop() {
            let (ws, mut snap_caseload) = sample_fixture();
            snap_caseload.intake.as_mut().unwrap().diffs.clear();
            let calls = std::sync::Mutex::new(Vec::<DecisionRequest>::new());
            struct SnapshotProvider<'a>(&'a std::sync::Mutex<Vec<DecisionRequest>>);
            impl StructuredModelProvider for SnapshotProvider<'_> {
                fn generate_structured(
                    &self,
                    _: &GenerationRequest,
                ) -> Result<GenerationResponse, ProviderError> {
                    unreachable!()
                }
                fn evaluate_decisions(
                    &self,
                    request: &DecisionRequest,
                ) -> Result<DecisionResponse, ProviderError> {
                    self.0.lock().unwrap().push(request.clone());
                    assert!(!request.questions.contains_key("diff_triggered"));
                    let mut scores = BTreeMap::new();
                    for key in request.questions.keys() {
                        let val = if key == "governed_construct_present"
                            || key.starts_with("file_construct_present:")
                        {
                            0.95
                        } else if key == "evidence_sufficient" {
                            0.20
                        } else if key == "claims_exception"
                            || key.starts_with("file_exception:")
                            || key.starts_with("span_exception:")
                        {
                            0.04
                        } else {
                            0.94
                        };
                        scores.insert(key.clone(), val);
                    }
                    Ok(DecisionResponse {
                        scores,
                        resolved_model: "gemini-decision-2".to_string(),
                        latency: std::time::Duration::from_millis(10),
                        usage: TokenUsage::default(),
                    })
                }
            }
            let snap_out = execute_vet(
                &VetOptions::default(),
                snap_caseload,
                &ws,
                &SnapshotProvider(&calls),
            )
            .expect("snapshot vet");
            assert_eq!(
                calls.lock().unwrap().len(),
                2,
                "single-slice snapshot filing must not invoke enriched re-vet even when evidence_sufficient is low"
            );
            let snap_case = &snap_out.vetting.unwrap().cases[".canons/cli/clean-rule.md"];
            assert_eq!(snap_case.diff_triggered_score, None);
            assert_eq!(snap_case.revet_outcome, None);
        }

        #[test]
        fn test_hot_per_file_diff_triggered_blocks_whole_slice_diff_unaffected_clearance() {
            let (ws, caseload) = sample_fixture();
            // Whole-slice diff_triggered dilutes to 0.08 (< 0.20), while per-file diff_triggered
            // is 0.27 (>= 0.20) and whole-slice direct is 0.67 (< 0.80) -> must stay Contested.
            struct DilutedWholeDiffProvider;
            impl StructuredModelProvider for DilutedWholeDiffProvider {
                fn generate_structured(
                    &self,
                    _: &GenerationRequest,
                ) -> Result<GenerationResponse, ProviderError> {
                    unreachable!()
                }
                fn evaluate_decisions(
                    &self,
                    request: &DecisionRequest,
                ) -> Result<DecisionResponse, ProviderError> {
                    let mut scores = BTreeMap::new();
                    for key in request.questions.keys() {
                        let val = if key == "governed_construct_present"
                            || key.starts_with("file_construct_present:")
                            || key == "evidence_sufficient"
                        {
                            0.95
                        } else if key == "diff_triggered" {
                            0.08
                        } else if key.starts_with("file_diff_triggered:") {
                            0.27
                        } else if key == "claims_exception"
                            || key.starts_with("file_exception:")
                            || key.starts_with("span_exception:")
                        {
                            0.04
                        } else if key == "compliant" {
                            0.67
                        } else {
                            0.84
                        };
                        scores.insert(key.clone(), val);
                    }
                    Ok(DecisionResponse {
                        scores,
                        resolved_model: "gemini-decision-2".to_string(),
                        latency: std::time::Duration::from_millis(10),
                        usage: TokenUsage::default(),
                    })
                }
            }

            let out = execute_vet(
                &VetOptions::default(),
                caseload,
                &ws,
                &DilutedWholeDiffProvider,
            )
            .expect("vet with diluted whole-slice diff_triggered");
            let case = &out.vetting.unwrap().cases[".canons/cli/contested-rule.md"];
            assert_eq!(
                case.vetting_status,
                VettingStatus::Contested,
                "hot per-file diff_triggered (0.27) must block whole-slice DiffUnaffected clearance"
            );
            assert_eq!(case.diff_triggered_score, Some(0.27));
        }

        fn mixed_path_diff_fixture() -> (&'static str, WorkspaceSnapshot, Caseload) {
            let canon_ref = ".canons/cli/mixed-path-rule.md";
            let canon_md = "---\ninspect: diff\n---\n# Mixed Path Rule\n\n## What\nCanons must stay reusable.\n";
            let canon =
                crate::canon::parse_canon(canon_md, &ParseCanonOptions::with_source_ref(canon_ref))
                    .expect("parse canon");
            let ws = WorkspaceSnapshot::new()
                .with_canon(canon_ref, canon)
                .with_file_content("src/renamed.rs", "// pre-existing context\n")
                .with_file_content("src/edited.rs", "fn updated() {}\n");

            let caseload = Caseload::new()
                .with_intake(CaseloadIntake {
                    diffs: BTreeMap::from([
                        (
                            "src/renamed.rs".to_string(),
                            FileArtifact {
                                path: "src/renamed.rs".to_string(),
                                previous_path: Some("src/old_name.rs".to_string()),
                                status: FileChangeStatus::Renamed,
                                lines_added: 0,
                                lines_deleted: 0,
                                patch: Some("@@ -1 +1 @@\n // pre-existing context\n".to_string()),
                                patch_omission_reason: None,
                                content: None,
                                content_omission_reason: None,
                            },
                        ),
                        (
                            "src/edited.rs".to_string(),
                            FileArtifact {
                                path: "src/edited.rs".to_string(),
                                previous_path: None,
                                status: FileChangeStatus::Modified,
                                lines_added: 1,
                                lines_deleted: 0,
                                patch: Some("@@ -0,0 +1 @@\n+fn updated() {}\n".to_string()),
                                patch_omission_reason: None,
                                content: None,
                                content_omission_reason: None,
                            },
                        ),
                    ]),
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery {
                    mode: DiscoveryMode::Triggered,
                    candidate_canons: vec![canon_ref.to_string()],
                    ..CaseloadDiscovery::default()
                })
                .with_validation(CaseloadValidation::default())
                .with_docket(CaseloadDocket::from_cases(BTreeMap::from([(
                    canon_ref.to_string(),
                    CanonDocketAssessment {
                        colorability_summary: "Colorable.".to_string(),
                        colorability_score: 0.92,
                        colorability_status: ColorabilityStatus::Docketed,
                    },
                )])))
                .with_evidence(CaseloadEvidence::from_exhibits(BTreeMap::from([(
                    canon_ref.to_string(),
                    vec![
                        ExhibitAssessment {
                            file_path: "src/renamed.rs".to_string(),
                            admissibility_summary: "Admitted.".to_string(),
                            admissibility_score: 0.90,
                            admissibility_status: AdmissibilityStatus::Admitted,
                            chunks: Vec::new(),
                        },
                        ExhibitAssessment {
                            file_path: "src/edited.rs".to_string(),
                            admissibility_summary: "Admitted.".to_string(),
                            admissibility_score: 0.90,
                            admissibility_status: AdmissibilityStatus::Admitted,
                            chunks: Vec::new(),
                        },
                    ],
                )])));
            (canon_ref, ws, caseload)
        }

        #[test]
        fn test_mixed_path_slice_reports_mixed_paths_and_carries_forward_as_pass_in_audit() {
            let (canon_ref, ws, caseload) = mixed_path_diff_fixture();

            struct MixedPathProvider;
            impl StructuredModelProvider for MixedPathProvider {
                fn generate_structured(
                    &self,
                    _: &GenerationRequest,
                ) -> Result<GenerationResponse, ProviderError> {
                    unreachable!("audit must not invoke generator for vetted cases")
                }
                fn evaluate_decisions(
                    &self,
                    request: &DecisionRequest,
                ) -> Result<DecisionResponse, ProviderError> {
                    let mut scores = BTreeMap::new();
                    for key in request.questions.keys() {
                        let val = if key == "compliant" {
                            0.88
                        } else if key == "file:src/renamed.rs" {
                            0.476
                        } else if key == "file:src/edited.rs" {
                            0.92
                        } else if key == "diff_triggered"
                            || key == "file_diff_triggered:src/edited.rs"
                        {
                            0.888
                        } else if key == "file_diff_triggered:src/renamed.rs" {
                            0.038
                        } else if key == "governed_construct_present"
                            || key.starts_with("file_construct_present:")
                        {
                            0.971
                        } else if key == "evidence_sufficient" {
                            0.901
                        } else if key == "claims_exception"
                            || key.starts_with("file_exception:")
                            || key.starts_with("span_exception:")
                        {
                            0.011
                        } else {
                            0.90
                        };
                        scores.insert(key.clone(), val);
                    }
                    Ok(DecisionResponse {
                        scores,
                        resolved_model: "gemini-decision-2".to_string(),
                        latency: std::time::Duration::from_millis(10),
                        usage: TokenUsage::default(),
                    })
                }
            }

            let vetted = execute_vet(&VetOptions::default(), caseload, &ws, &MixedPathProvider)
                .expect("vet mixed-path slice");
            let case = &vetted.vetting.as_ref().expect("vetting").cases[canon_ref];
            assert_eq!(case.vetting_status, VettingStatus::Vetted);
            assert!(
                case.vetting_summary.contains("multi-path slice clearance"),
                "expected multi-path provenance summary, got: {}",
                case.vetting_summary
            );
            assert!(
                !case.vetting_summary.contains("direct 0.476 >="),
                "must not emit contradictory direct threshold claim, got: {}",
                case.vetting_summary
            );

            let audited = crate::audit::execute_audit(
                &crate::audit::AuditOptions::default(),
                vetted,
                &ws,
                &MixedPathProvider,
            )
            .expect("audit fold-forward of mixed-path vetted case");
            let verdict = audited.verdict.expect("verdict");
            assert_eq!(verdict.status, crate::caseload::VerdictStatus::Pass);
            assert_eq!(verdict.passed_count(), 1);
            assert_eq!(verdict.failed_count(), 0);
            assert!((verdict.adjudications[0].compliance_score - 0.92).abs() < 1e-9);
        }
    }

    mod enriched_revet_promotion {
        use super::*;

        fn base_overlay_revet_fixture() -> (&'static str, WorkspaceSnapshot, Caseload) {
            let canon_ref = ".canons/cli/base-overlay-rule.md";
            let canon_md = "---\ninspect: diff\n---\n# Base Overlay Rule\n\n## What\nEvery handler must call validate_input.\n";
            let mut base_lines: Vec<String> = (1..=120)
                .map(|i| format!("fn helper_{i}() -> usize {{ {i} }}"))
                .collect();
            base_lines.push("fn target_handler() { old_body(); }".to_string());
            let base_file = format!("{}\n", base_lines.join("\n"));

            let patch = "@@ -119,3 +119,3 @@\n fn helper_119() -> usize { 119 }\n fn helper_120() -> usize { 120 }\n-fn target_handler() { old_body(); }\n+fn target_handler() { validate_input(); }\n";
            let canon =
                crate::canon::parse_canon(canon_md, &ParseCanonOptions::with_source_ref(canon_ref))
                    .expect("parse canon");
            let mut ws = WorkspaceSnapshot::new()
                .with_canon(canon_ref, canon)
                .with_file_content("src/handler.rs", &base_file);

            let caseload = Caseload::new()
                .with_intake(CaseloadIntake {
                    workspace_state: crate::caseload::WorkspaceState::Base,
                    diffs: BTreeMap::from([(
                        "src/handler.rs".to_string(),
                        FileArtifact {
                            path: "src/handler.rs".to_string(),
                            previous_path: None,
                            status: FileChangeStatus::Modified,
                            lines_added: 1,
                            lines_deleted: 1,
                            patch: Some(patch.to_string()),
                            patch_omission_reason: None,
                            content: None,
                            content_omission_reason: None,
                        },
                    )]),
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery {
                    mode: DiscoveryMode::Triggered,
                    candidate_canons: vec![canon_ref.to_string()],
                    ..CaseloadDiscovery::default()
                })
                .with_validation(CaseloadValidation::default())
                .with_docket(CaseloadDocket::from_cases(BTreeMap::from([(
                    canon_ref.to_string(),
                    CanonDocketAssessment {
                        colorability_summary: "Colorable.".to_string(),
                        colorability_score: 0.9,
                        colorability_status: ColorabilityStatus::Docketed,
                    },
                )])))
                .with_evidence(CaseloadEvidence::from_exhibits(BTreeMap::from([(
                    canon_ref.to_string(),
                    vec![ExhibitAssessment {
                        file_path: "src/handler.rs".to_string(),
                        admissibility_summary: "Admitted.".to_string(),
                        admissibility_score: 0.92,
                        admissibility_status: AdmissibilityStatus::Admitted,
                        chunks: Vec::new(),
                    }],
                )])));
            crate::audit::materialize_base_diff_exhibits(
                &["src/handler.rs".to_string()],
                caseload.intake.as_ref().expect("intake"),
                &mut ws,
                None,
            );
            (canon_ref, ws, caseload)
        }

        #[test]
        fn test_enriched_revet_promotes_low_evidence_clears_and_respects_base_overlay() {
            let (canon_ref, ws, caseload) = base_overlay_revet_fixture();

            let calls = std::sync::Mutex::new(Vec::<DecisionRequest>::new());
            struct RevetClearProvider<'a>(&'a std::sync::Mutex<Vec<DecisionRequest>>);
            impl StructuredModelProvider for RevetClearProvider<'_> {
                fn generate_structured(
                    &self,
                    _: &GenerationRequest,
                ) -> Result<GenerationResponse, ProviderError> {
                    unreachable!()
                }
                fn evaluate_decisions(
                    &self,
                    request: &DecisionRequest,
                ) -> Result<DecisionResponse, ProviderError> {
                    let mut guard = self.0.lock().unwrap();
                    let is_revet = !request.questions.contains_key("evidence_sufficient");
                    guard.push(request.clone());
                    let mut scores = BTreeMap::new();
                    for key in request.questions.keys() {
                        let val = if key == "governed_construct_present"
                            || key.starts_with("file_construct_present:")
                            || key == "diff_triggered"
                            || key.starts_with("file_diff_triggered:")
                        {
                            0.92
                        } else if key == "evidence_sufficient" {
                            0.22
                        } else if key == "claims_exception"
                            || key.starts_with("file_exception:")
                            || key.starts_with("span_exception:")
                        {
                            0.04
                        } else if is_revet {
                            0.95
                        } else {
                            0.35
                        };
                        scores.insert(key.clone(), val);
                    }
                    Ok(DecisionResponse {
                        scores,
                        resolved_model: "gemini-decision-2".to_string(),
                        latency: std::time::Duration::from_millis(10),
                        usage: TokenUsage::default(),
                    })
                }
            }

            let out = execute_vet(
                &VetOptions {
                    diff_head_lines: 10,
                    ..VetOptions::default()
                },
                caseload,
                &ws,
                &RevetClearProvider(&calls),
            )
            .expect("enriched re-vet");
            let recorded = calls.lock().unwrap();
            assert_eq!(
                recorded.len(),
                2,
                "must run initial slice vet and selective enriched re-vet"
            );
            assert!(
                recorded[0].state.contains("elided"),
                "initial slice vet with diff_head_lines=10 should elide lines 11..118"
            );
            assert!(
                !recorded[1].state.contains("elided")
                    && recorded[1].state.contains("fn helper_60()")
                    && recorded[1]
                        .state
                        .contains("+ 121 | fn target_handler() { validate_input(); }"),
                "enriched re-vet must materialize full post-patch file via base overlay with diff markers preserved"
            );
            let assessment = &out.vetting.unwrap().cases[canon_ref];
            assert_eq!(assessment.vetting_status, VettingStatus::Vetted);
            assert_eq!(
                assessment.revet_outcome,
                Some(crate::caseload::VettingRevetOutcome::Cleared)
            );
            assert_eq!(assessment.evidence_sufficient_score, Some(0.22));
            assert!(
                assessment
                    .vetting_summary
                    .contains("enriched re-vet cleared")
            );
        }

        #[test]
        fn test_enriched_revet_promotes_high_direct_low_evidence_and_fails_closed_on_overflow() {
            let (ws, caseload) = sample_fixture();
            // High direct (0.94) + low evidence_sufficient (0.18) -> promotes to enriched re-vet,
            // which catches violation (remained_contested) on clean-rule and hits HTTP 400 overflow
            // (skipped_budget_exceeded, failing closed to Contested) on contested-rule.
            struct HighDirectRevetProvider;
            impl StructuredModelProvider for HighDirectRevetProvider {
                fn generate_structured(
                    &self,
                    _: &GenerationRequest,
                ) -> Result<GenerationResponse, ProviderError> {
                    unreachable!()
                }
                fn evaluate_decisions(
                    &self,
                    request: &DecisionRequest,
                ) -> Result<DecisionResponse, ProviderError> {
                    let is_revet = !request.questions.contains_key("evidence_sufficient");
                    if is_revet && request.state.contains("contested-rule.md") {
                        return Err(ProviderError::HttpStatus {
                            model_specifier: request.model_specifier.clone(),
                            status_code: 400,
                            detail: "max_tokens_exceeded".to_string(),
                            diagnostic: "HTTP 400 max_tokens_exceeded".to_string(),
                        });
                    }
                    let mut scores = BTreeMap::new();
                    for key in request.questions.keys() {
                        let val = if key == "governed_construct_present"
                            || key.starts_with("file_construct_present:")
                            || key == "diff_triggered"
                            || key.starts_with("file_diff_triggered:")
                        {
                            0.92
                        } else if key == "evidence_sufficient" {
                            0.18
                        } else if key == "claims_exception"
                            || key.starts_with("file_exception:")
                            || key.starts_with("span_exception:")
                        {
                            0.04
                        } else if is_revet {
                            0.14
                        } else {
                            0.94
                        };
                        scores.insert(key.clone(), val);
                    }
                    Ok(DecisionResponse {
                        scores,
                        resolved_model: "gemini-decision-2".to_string(),
                        latency: std::time::Duration::from_millis(10),
                        usage: TokenUsage::default(),
                    })
                }
            }

            let out = execute_vet(
                &VetOptions::default(),
                caseload,
                &ws,
                &HighDirectRevetProvider,
            )
            .expect("high-direct low-evidence enriched re-vet");
            let vetting = out.vetting.unwrap();
            let clean = &vetting.cases[".canons/cli/clean-rule.md"];
            assert_eq!(clean.vetting_status, VettingStatus::Contested);
            assert_eq!(
                clean.revet_outcome,
                Some(crate::caseload::VettingRevetOutcome::RemainedContested)
            );

            let overflow = &vetting.cases[".canons/cli/contested-rule.md"];
            assert_eq!(overflow.vetting_status, VettingStatus::Contested);
            assert_eq!(
                overflow.revet_outcome,
                Some(crate::caseload::VettingRevetOutcome::SkippedBudgetExceeded)
            );
        }
    }
}
