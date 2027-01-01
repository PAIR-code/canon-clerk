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

//! Core domain execution engine for the `dismiss` Caseload DAG stage
//! (`docs/architecture/nodes/dismiss.md`).

mod decision;
mod prompts;
mod scoring;
mod slices;

use crate::canon::Canon;
use crate::caseload::{
    Caseload, CaseloadDiscovery, CaseloadDismissal, CaseloadIntake,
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
use crate::vet::slices::DiscriminativeCasePlan;
use scoring::DismissThresholds;
use slices::build_unfenced_case_plan;
use std::fmt;
use std::num::NonZeroUsize;
use std::time::Duration;

/// Default conservative low-confidence governed-construct absence threshold for `dismiss`.
pub const DEFAULT_DISMISS_CONSTRUCT_PRESENT_THRESHOLD: f64 = 0.20;

/// Default conservative low-confidence diff-unaffected threshold for `dismiss`.
pub const DEFAULT_DISMISS_DIFF_TRIGGERED_THRESHOLD: f64 = 0.20;

/// Default discriminative exception-claim escalation threshold for `dismiss`.
pub const DEFAULT_DISMISS_EXCEPTION_CLAIM_THRESHOLD: f64 = 0.50;

/// Default strict high-confidence statute-aware exception-satisfaction threshold for `dismiss`.
pub const DEFAULT_DISMISS_EXCEPTION_SATISFIED_THRESHOLD: f64 = 0.90;

/// Default maximum concurrent in-flight per-case dismissal calls during `dismiss`.
pub const DEFAULT_DISMISS_MAX_CONCURRENT_CALLS: usize = 4;

/// Environment variable name for overriding `--dismiss-concurrency`.
pub const ENV_DISMISS_CONCURRENCY: &str = "CANON_CLERK_DISMISS_CONCURRENCY";

/// Domain input parameters for executing the `dismiss` pipeline stage.
#[derive(Debug, Clone, PartialEq)]
pub struct DismissOptions {
    /// Resolved discriminative `<provider>:<model>` specifier for `dismiss`.
    pub model: String,
    /// Governed-construct absence dismissal threshold in `[0.0, 1.0]`.
    pub construct_present_threshold: f64,
    /// Diff-unaffected dismissal threshold in `[0.0, 1.0]`.
    pub diff_triggered_threshold: f64,
    /// Exception-claim escalation threshold in `[0.0, 1.0]`.
    pub exception_claim_threshold: f64,
    /// Statute-aware exception-satisfaction dismissal threshold in `[0.0, 1.0]`.
    pub exception_satisfied_threshold: f64,
    /// Per-request timeout ceiling.
    pub timeout: Duration,
    /// Optional maximum concurrent in-flight per-case calls (`>= 1`); when `None`, falls back to
    /// the active model's default concurrency cap (or `DEFAULT_DISMISS_MAX_CONCURRENT_CALLS`).
    pub max_concurrent_calls: Option<NonZeroUsize>,
    /// Post-image head-context line budget for modified diff exhibits (`0` disables).
    pub diff_head_lines: usize,
}

impl Default for DismissOptions {
    fn default() -> Self {
        Self {
            model: DEFAULT_GOOGLE_DISCRIMINATOR_MODEL.to_string(),
            construct_present_threshold: DEFAULT_DISMISS_CONSTRUCT_PRESENT_THRESHOLD,
            diff_triggered_threshold: DEFAULT_DISMISS_DIFF_TRIGGERED_THRESHOLD,
            exception_claim_threshold: DEFAULT_DISMISS_EXCEPTION_CLAIM_THRESHOLD,
            exception_satisfied_threshold: DEFAULT_DISMISS_EXCEPTION_SATISFIED_THRESHOLD,
            timeout: DEFAULT_GENERATION_TIMEOUT,
            max_concurrent_calls: None,
            diff_head_lines: DEFAULT_DIFF_HEAD_LINES,
        }
    }
}

/// Domain errors produced during `dismiss` execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DismissError {
    /// Configured threshold is non-finite or outside `[0.0, 1.0]`.
    InvalidThreshold { detail: String },
    /// Case-or-Controversy violation: `.intake` is missing from the incoming `Caseload`.
    MissingIntake,
    /// Prerequisite `.discovery` namespace is missing from the incoming `Caseload`.
    MissingDiscovery,
    /// Upstream `.validation` recorded one or more candidate canon lint errors.
    ValidationFailed,
    /// Direct prerequisite `.evidence` namespace is missing from the incoming `Caseload`.
    MissingEvidence,
    /// A generative model was configured on `dismiss` instead of a discriminative `Noul` model.
    UnsupportedGenerativeModel { specifier: String },
    /// An active canon listed in `.evidence.active_cases` is absent from the workspace snapshot.
    MissingActiveCanon { canon_ref: String },
    /// Model provider returned a transport, HTTP, block, or schema decoding error.
    Provider(ProviderError),
}

impl fmt::Display for DismissError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidThreshold { detail } => {
                write!(f, "Invalid dismiss threshold: {detail}.")
            }
            Self::MissingIntake => write!(
                f,
                "Pre-trial dismissal screening (`dismiss`) requires an underlying filing in `.intake` (Case-or-Controversy invariant).\n  \
                 Hint: Pipe a diff (`--diff -`), specify target paths (`src/...`, `-`, `--all-targets`), \
                 or pass `--caseload <PATH|->` with `.intake` populated."
            ),
            Self::MissingDiscovery => write!(
                f,
                "Pre-trial dismissal screening (`dismiss`) requires a resolved `.discovery` namespace.\n  \
                 Hint: Run `canon-clerk discover` first or invoke `canon-clerk dismiss` with a filing source."
            ),
            Self::ValidationFailed => write!(
                f,
                "Cannot execute `dismiss` because one or more candidate canons failed static validation.\n  \
                 Hint: Run `canon-clerk validate` to inspect and repair malformed candidate canons."
            ),
            Self::MissingEvidence => write!(
                f,
                "Pre-trial dismissal screening (`dismiss`) requires a resolved `.evidence` namespace from `admit`.\n  \
                 Hint: Run `canon-clerk admit` first or invoke `canon-clerk dismiss` directly to execute screening upstream."
            ),
            Self::UnsupportedGenerativeModel { specifier } => write!(
                f,
                "Generative model `{specifier}` cannot be used for `dismiss` \
                 (`dismiss` requires a discriminative `Noul` decision model).\n  \
                 Hint: Configure a discriminator on `--dismiss-model` such as `{DEFAULT_GOOGLE_DISCRIMINATOR_MODEL}`, \
                 `{DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL}`, or `{DEFAULT_LOCAL_DISCRIMINATOR_MODEL}`."
            ),
            Self::MissingActiveCanon { canon_ref } => write!(
                f,
                "Active case canon `{canon_ref}` referenced in `.evidence.active_cases` was not found in the workspace snapshot.\n  \
                 Hint: Re-run `canon-clerk admit` or `canon-clerk dismiss` against the current workspace."
            ),
            Self::Provider(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for DismissError {}

impl From<ProviderError> for DismissError {
    fn from(err: ProviderError) -> Self {
        Self::Provider(err)
    }
}

pub(super) struct PreparedDismissCase<'a> {
    pub(super) canon_ref: String,
    pub(super) canon: &'a Canon,
    pub(super) admitted_exhibits: Vec<&'a ExhibitAssessment>,
    pub(super) discriminative_plan: DiscriminativeCasePlan,
}

fn validate_dismiss_options(options: &DismissOptions) -> Result<DismissThresholds, DismissError> {
    let construct_present = normalize_vetting_score(options.construct_present_threshold)
        .map_err(|detail| DismissError::InvalidThreshold { detail })?;
    let diff_triggered = normalize_vetting_score(options.diff_triggered_threshold)
        .map_err(|detail| DismissError::InvalidThreshold { detail })?;
    let exception_claim = normalize_vetting_score(options.exception_claim_threshold)
        .map_err(|detail| DismissError::InvalidThreshold { detail })?;
    let exception_satisfied = normalize_vetting_score(options.exception_satisfied_threshold)
        .map_err(|detail| DismissError::InvalidThreshold { detail })?;
    Ok(DismissThresholds {
        construct_present,
        diff_triggered,
        exception_claim,
        exception_satisfied,
    })
}

fn attach_dismiss_thresholds(
    dismissal: CaseloadDismissal,
    thresholds: DismissThresholds,
) -> CaseloadDismissal {
    dismissal
        .with_construct_present_threshold(thresholds.construct_present)
        .with_diff_triggered_threshold(thresholds.diff_triggered)
        .with_exception_claim_threshold(thresholds.exception_claim)
        .with_exception_satisfied_threshold(thresholds.exception_satisfied)
}

/// Executes the pure `dismiss` domain stage against an in-memory [`WorkspaceSnapshot`] and
/// hexagonal [`StructuredModelProvider`] (`docs/architecture/nodes/dismiss.md` §4).
///
/// # Errors
///
/// Returns [`DismissError`] if any threshold option is invalid, a required upstream caseload
/// namespace (`.intake`, `.discovery`, `.evidence`) is missing, static canon validation failed,
/// a generative model is bound to `dismiss`, an active canon is absent from `workspace`, or the
/// provider fails.
pub fn execute_dismiss(
    options: &DismissOptions,
    caseload: Caseload,
    workspace: &WorkspaceSnapshot,
    provider: &dyn StructuredModelProvider,
) -> Result<Caseload, DismissError> {
    let thresholds = validate_dismiss_options(options)?;

    if caseload.dismissal.is_some() {
        return Ok(caseload);
    }

    let intake = caseload
        .intake
        .as_ref()
        .ok_or(DismissError::MissingIntake)?;
    let discovery = caseload
        .discovery
        .as_ref()
        .ok_or(DismissError::MissingDiscovery)?;

    if caseload
        .validation
        .as_ref()
        .is_some_and(|val| val.has_errors)
    {
        return Err(DismissError::ValidationFailed);
    }

    let evidence = caseload
        .evidence
        .as_ref()
        .ok_or(DismissError::MissingEvidence)?;
    if evidence.active_cases.is_empty() {
        return Ok(caseload.with_dismissal(attach_dismiss_thresholds(
            CaseloadDismissal::default(),
            thresholds,
        )));
    }

    let mut active_entries = Vec::new();
    for canon_ref in &evidence.active_cases {
        let canon =
            workspace
                .canons
                .get(canon_ref)
                .ok_or_else(|| DismissError::MissingActiveCanon {
                    canon_ref: canon_ref.clone(),
                })?;
        let admitted = evidence.admitted_exhibits_for(canon_ref);
        if !admitted.is_empty() {
            active_entries.push((canon_ref.clone(), canon, admitted));
        }
    }

    if active_entries.is_empty() {
        return Ok(caseload.with_dismissal(attach_dismiss_thresholds(
            CaseloadDismissal::default(),
            thresholds,
        )));
    }

    if !is_discriminative_model(&options.model) {
        return Err(DismissError::UnsupportedGenerativeModel {
            specifier: options.model.clone(),
        });
    }

    let prepared_cases = prepare_dismiss_cases(
        active_entries,
        &options.model,
        intake,
        discovery,
        workspace,
        options.diff_head_lines,
    );

    let concurrency_limit = options
        .max_concurrent_calls
        .map(NonZeroUsize::get)
        .unwrap_or_else(|| {
            default_concurrency_for_model(&options.model, DEFAULT_DISMISS_MAX_CONCURRENT_CALLS)
        });

    let cases = decision::execute_discriminative_dismissal(
        &prepared_cases,
        &decision::DiscriminativeDismissParams {
            dismiss_model: &options.model,
            thresholds,
            concurrency_limit,
            timeout: options.timeout,
            intake,
        },
        provider,
    )?;

    Ok(caseload.with_dismissal(attach_dismiss_thresholds(
        CaseloadDismissal::from_cases(cases),
        thresholds,
    )))
}

fn prepare_dismiss_cases<'a>(
    active_entries: Vec<(String, &'a Canon, Vec<&'a ExhibitAssessment>)>,
    dismiss_model: &str,
    intake: &CaseloadIntake,
    discovery: &CaseloadDiscovery,
    workspace: &WorkspaceSnapshot,
    diff_head_lines: usize,
) -> Vec<PreparedDismissCase<'a>> {
    let profile = DecisionBudgetProfile::for_model(dismiss_model);
    active_entries
        .into_iter()
        .map(|(canon_ref, canon, admitted)| {
            let discriminative_plan = build_unfenced_case_plan(
                &canon_ref,
                canon,
                &admitted,
                intake,
                discovery,
                workspace,
                profile,
                diff_head_lines,
            );
            PreparedDismissCase {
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
        AdmissibilityStatus, CaseDismissalDisposition, CaseloadDiscovery, CaseloadEvidence,
        CaseloadIntake, DiscoveryMode, DismissalReason, ExhibitAssessment, ExhibitDisposition,
        FileArtifact, FileChangeStatus,
    };
    use crate::provider::{
        DecisionRequest, DecisionResponse, GenerationRequest, GenerationResponse, TokenUsage,
    };
    use std::collections::BTreeMap;

    struct StubDismissProvider {
        scores: BTreeMap<String, f64>,
    }

    impl StructuredModelProvider for StubDismissProvider {
        fn generate_structured(
            &self,
            _request: &GenerationRequest,
        ) -> Result<GenerationResponse, ProviderError> {
            unreachable!("dismiss never calls generate_structured")
        }

        fn evaluate_decisions(
            &self,
            request: &DecisionRequest,
        ) -> Result<DecisionResponse, ProviderError> {
            let mut out = BTreeMap::new();
            for key in request.questions.keys() {
                let score = self.scores.get(key).copied().unwrap_or(0.5);
                out.insert(key.clone(), score);
            }
            Ok(DecisionResponse {
                scores: out,
                resolved_model: request.model_specifier.clone(),
                usage: TokenUsage::default(),
                latency: Duration::from_millis(1),
            })
        }
    }

    fn base_fixture(canon_src: &str, files: &[&str]) -> (Caseload, WorkspaceSnapshot) {
        let canon_ref = ".canons/rule.canon.md".to_string();
        let canon = crate::canon::parse_canon(canon_src, &ParseCanonOptions::default())
            .expect("parse canon");
        let mut workspace = WorkspaceSnapshot::default();
        workspace.canons.insert(canon_ref.clone(), canon);

        let mut intake = CaseloadIntake::default();
        let mut exhibits = Vec::new();
        for &path in files {
            workspace
                .file_contents
                .insert(path.to_string(), "fn demo() {}\n".to_string());
            intake.diffs.insert(
                path.to_string(),
                FileArtifact {
                    path: path.to_string(),
                    status: FileChangeStatus::Modified,
                    previous_path: None,
                    lines_added: 1,
                    lines_deleted: 1,
                    patch: Some("@@ -1,1 +1,1 @@\n-fn old() {}\n+fn demo() {}\n".to_string()),
                    content: None,
                    patch_omission_reason: None,
                    content_omission_reason: None,
                },
            );
            exhibits.push(ExhibitAssessment {
                file_path: path.to_string(),
                admissibility_summary: "Admitted.".to_string(),
                admissibility_score: 0.9,
                admissibility_status: AdmissibilityStatus::Admitted,
                chunks: Vec::new(),
            });
        }

        let mut exhibit_map = BTreeMap::new();
        exhibit_map.insert(canon_ref.clone(), exhibits);
        let evidence = CaseloadEvidence::from_exhibits(exhibit_map);
        let discovery = CaseloadDiscovery {
            mode: DiscoveryMode::Triggered,
            target_files: files.iter().map(|s| s.to_string()).collect(),
            candidate_canons: vec![canon_ref],
            ..CaseloadDiscovery::default()
        };
        let caseload = Caseload::new()
            .with_intake(intake)
            .with_discovery(discovery)
            .with_evidence(evidence);
        (caseload, workspace)
    }

    mod three_way_routing {
        use super::*;

        #[test]
        fn test_per_exhibit_three_way_routing_dismissed_retained_and_escalated() {
            let canon_src = "\
# No Unwrap\n\n\
Code MUST NOT call `.unwrap()`.\n\n\
## Exception\n\n\
Test modules MAY call `.unwrap()`.\n";
            let (caseload, workspace) = base_fixture(
                canon_src,
                &["src/absent.rs", "src/clean.rs", "src/waiver.rs"],
            );

            let mut scores = BTreeMap::new();
            scores.insert("governed_construct_present".to_string(), 0.90);
            scores.insert("construct_added_or_modified_by_diff".to_string(), 0.90);
            scores.insert("construct_removed_by_diff".to_string(), 0.05);
            scores.insert("companion_obligation_triggered_by_diff".to_string(), 0.05);
            scores.insert("claims_exception".to_string(), 0.10);
            scores.insert("exception_claimed:0".to_string(), 0.10);
            scores.insert("exception_satisfied:0".to_string(), 0.10);

            scores.insert("file_construct_present:src/absent.rs".to_string(), 0.05);
            scores.insert(
                "file_construct_added_or_modified_by_diff:src/absent.rs".to_string(),
                0.05,
            );
            scores.insert(
                "file_construct_removed_by_diff:src/absent.rs".to_string(),
                0.02,
            );
            scores.insert(
                "file_companion_obligation_triggered_by_diff:src/absent.rs".to_string(),
                0.02,
            );
            scores.insert("file_claims_exception:src/absent.rs".to_string(), 0.02);
            scores.insert("file_exception_claimed:0:src/absent.rs".to_string(), 0.02);
            scores.insert("file_exception_satisfied:0:src/absent.rs".to_string(), 0.02);

            scores.insert("file_construct_present:src/clean.rs".to_string(), 0.90);
            scores.insert(
                "file_construct_added_or_modified_by_diff:src/clean.rs".to_string(),
                0.80,
            );
            scores.insert(
                "file_construct_removed_by_diff:src/clean.rs".to_string(),
                0.05,
            );
            scores.insert(
                "file_companion_obligation_triggered_by_diff:src/clean.rs".to_string(),
                0.05,
            );
            scores.insert("file_claims_exception:src/clean.rs".to_string(), 0.05);
            scores.insert("file_exception_claimed:0:src/clean.rs".to_string(), 0.05);
            scores.insert("file_exception_satisfied:0:src/clean.rs".to_string(), 0.05);

            scores.insert("file_construct_present:src/waiver.rs".to_string(), 0.95);
            scores.insert(
                "file_construct_added_or_modified_by_diff:src/waiver.rs".to_string(),
                0.90,
            );
            scores.insert(
                "file_construct_removed_by_diff:src/waiver.rs".to_string(),
                0.05,
            );
            scores.insert(
                "file_companion_obligation_triggered_by_diff:src/waiver.rs".to_string(),
                0.05,
            );
            scores.insert("file_claims_exception:src/waiver.rs".to_string(), 0.40);
            scores.insert("file_exception_claimed:0:src/waiver.rs".to_string(), 0.88);
            scores.insert("file_exception_satisfied:0:src/waiver.rs".to_string(), 0.15);

            let provider = StubDismissProvider { scores };
            let result =
                execute_dismiss(&DismissOptions::default(), caseload, &workspace, &provider)
                    .expect("dismiss succeeds");
            let dismissal = result.dismissal.expect("dismissal populated");
            let case = &dismissal.cases[".canons/rule.canon.md"];

            assert_eq!(case.disposition, CaseDismissalDisposition::Retained);
            assert_eq!(case.dismissed_exhibits, vec!["src/absent.rs"]);
            assert_eq!(case.retained_exhibits, vec!["src/clean.rs"]);
            assert_eq!(case.escalated_exhibits, vec!["src/waiver.rs"]);
            assert_eq!(
                case.exhibits["src/absent.rs"].disposition,
                ExhibitDisposition::Dismissed
            );
            assert_eq!(
                case.exhibits["src/absent.rs"].dismissal_reason,
                Some(DismissalReason::ConstructAbsent)
            );
            assert_eq!(
                case.exhibits["src/waiver.rs"].disposition,
                ExhibitDisposition::Escalated
            );
            assert!(dismissal.dismissed_cases.is_empty());
            assert_eq!(dismissal.retained_cases, vec![".canons/rule.canon.md"]);
            assert_eq!(dismissal.escalated_cases, vec![".canons/rule.canon.md"]);
        }
    }

    mod sanctioned_exceptions {
        use super::*;

        #[test]
        fn test_sanctioned_exception_dismisses_case_and_records_clause_number() {
            let canon_src = "\
# No Unwrap\n\n\
Code MUST NOT call `.unwrap()`.\n\n\
## Exception\n\n\
Test modules MAY call `.unwrap()`.\n";
            let (caseload, workspace) = base_fixture(canon_src, &["src/tests.rs"]);

            let mut scores = BTreeMap::new();
            scores.insert("governed_construct_present".to_string(), 0.92);
            scores.insert("construct_added_or_modified_by_diff".to_string(), 0.85);
            scores.insert("construct_removed_by_diff".to_string(), 0.05);
            scores.insert("companion_obligation_triggered_by_diff".to_string(), 0.05);
            scores.insert("claims_exception".to_string(), 0.90);
            scores.insert("exception_claimed:0".to_string(), 0.91);
            scores.insert("exception_satisfied:0".to_string(), 0.95);
            scores.insert("file_construct_present:src/tests.rs".to_string(), 0.92);
            scores.insert(
                "file_construct_added_or_modified_by_diff:src/tests.rs".to_string(),
                0.85,
            );
            scores.insert(
                "file_construct_removed_by_diff:src/tests.rs".to_string(),
                0.05,
            );
            scores.insert(
                "file_companion_obligation_triggered_by_diff:src/tests.rs".to_string(),
                0.05,
            );
            scores.insert("file_claims_exception:src/tests.rs".to_string(), 0.90);
            scores.insert("file_exception_claimed:0:src/tests.rs".to_string(), 0.91);
            scores.insert("file_exception_satisfied:0:src/tests.rs".to_string(), 0.95);

            let provider = StubDismissProvider { scores };
            let result =
                execute_dismiss(&DismissOptions::default(), caseload, &workspace, &provider)
                    .expect("dismiss succeeds");
            let dismissal = result.dismissal.expect("dismissal populated");
            assert!(dismissal.is_all_dismissed());
            assert_eq!(dismissal.dismissed_cases, vec![".canons/rule.canon.md"]);
            let case = &dismissal.cases[".canons/rule.canon.md"];
            assert_eq!(case.disposition, CaseDismissalDisposition::Dismissed);
            assert_eq!(
                case.dismissal_reason,
                Some(DismissalReason::SanctionedException)
            );
            assert_eq!(case.matched_exception_clause, Some(1));
        }
    }

    struct CapturingDismissProvider {
        scores: BTreeMap<String, f64>,
        omit_keys: std::collections::BTreeSet<String>,
        captured_questions: std::sync::Mutex<Vec<BTreeMap<String, String>>>,
    }

    impl StructuredModelProvider for CapturingDismissProvider {
        fn generate_structured(
            &self,
            _request: &GenerationRequest,
        ) -> Result<GenerationResponse, ProviderError> {
            unreachable!("dismiss never calls generate_structured")
        }

        fn evaluate_decisions(
            &self,
            request: &DecisionRequest,
        ) -> Result<DecisionResponse, ProviderError> {
            self.captured_questions
                .lock()
                .expect("capture lock")
                .push(request.questions.clone());
            let mut out = BTreeMap::new();
            for key in request.questions.keys() {
                if self.omit_keys.contains(key) {
                    continue;
                }
                let score = self.scores.get(key).copied().unwrap_or(0.5);
                out.insert(key.clone(), score);
            }
            Ok(DecisionResponse {
                scores: out,
                resolved_model: request.model_specifier.clone(),
                usage: TokenUsage::default(),
                latency: Duration::from_millis(1),
            })
        }
    }

    fn non_diff_fixture(canon_src: &str, files: &[&str]) -> (Caseload, WorkspaceSnapshot) {
        let (mut caseload, workspace) = base_fixture(canon_src, files);
        if let Some(intake) = caseload.intake.as_mut() {
            intake.diffs.clear();
        }
        (caseload, workspace)
    }

    mod diff_affected_prompts {
        use super::*;

        #[test]
        fn test_diff_filing_emits_atomic_diff_affected_prompts() {
            let canon_src = "# Demo\n\nCode MUST stay clean.\n";
            let (caseload, workspace) = base_fixture(canon_src, &["AGENTS.md"]);
            let provider = CapturingDismissProvider {
                scores: BTreeMap::new(),
                omit_keys: std::collections::BTreeSet::new(),
                captured_questions: std::sync::Mutex::new(Vec::new()),
            };

            execute_dismiss(&DismissOptions::default(), caseload, &workspace, &provider)
                .expect("dismiss succeeds");

            let captured = provider.captured_questions.lock().expect("capture lock");
            let questions = captured.first().expect("at least one decision request");

            for key in [
                "construct_added_or_modified_by_diff",
                "file_construct_added_or_modified_by_diff:AGENTS.md",
            ] {
                let prompt = questions
                    .get(key)
                    .unwrap_or_else(|| panic!("expected diff-affected noul `{key}`"));
                assert!(prompt.contains("add or modify"));
                assert!(prompt.contains("even if the diff is completely compliant"));
                assert!(!prompt.contains("Assuming a violation"));
            }
            for key in [
                "construct_removed_by_diff",
                "file_construct_removed_by_diff:AGENTS.md",
            ] {
                let prompt = questions
                    .get(key)
                    .unwrap_or_else(|| panic!("expected diff-affected noul `{key}`"));
                assert!(prompt.contains("remove or delete"));
                assert!(prompt.contains("even if the removal is completely compliant"));
                assert!(!prompt.contains("Assuming a violation"));
            }
            for key in [
                "companion_obligation_triggered_by_diff",
                "file_companion_obligation_triggered_by_diff:AGENTS.md",
            ] {
                let prompt = questions
                    .get(key)
                    .unwrap_or_else(|| panic!("expected diff-affected noul `{key}`"));
                assert!(prompt.contains("antecedent `X`"));
                assert!(prompt.contains("companion update to `Y`"));
                assert!(!prompt.contains("Assuming a violation"));
            }
        }

        #[test]
        fn test_non_diff_filing_omits_diff_affected_prompts() {
            let canon_src = "# Demo\n\nCode MUST stay clean.\n";
            let (caseload, workspace) = non_diff_fixture(canon_src, &["AGENTS.md"]);
            let provider = CapturingDismissProvider {
                scores: BTreeMap::new(),
                omit_keys: std::collections::BTreeSet::new(),
                captured_questions: std::sync::Mutex::new(Vec::new()),
            };

            execute_dismiss(&DismissOptions::default(), caseload, &workspace, &provider)
                .expect("dismiss succeeds");

            let captured = provider.captured_questions.lock().expect("capture lock");
            let questions = captured.first().expect("at least one decision request");
            for key in [
                "construct_added_or_modified_by_diff",
                "construct_removed_by_diff",
                "companion_obligation_triggered_by_diff",
                "file_construct_added_or_modified_by_diff:AGENTS.md",
                "file_construct_removed_by_diff:AGENTS.md",
                "file_companion_obligation_triggered_by_diff:AGENTS.md",
            ] {
                assert!(!questions.contains_key(key));
            }
        }
    }

    mod diff_affected_max_pooling {
        use super::*;

        #[test]
        fn test_max_pools_across_all_three_diff_nouls_per_exhibit_and_gates_dismissal() {
            let canon_src = "# Demo\n\nCode MUST stay clean.\n";
            let (caseload, workspace) = base_fixture(
                canon_src,
                &[
                    "src/added.rs",
                    "src/removed.rs",
                    "src/companion.rs",
                    "src/untouched.rs",
                ],
            );

            let mut scores = BTreeMap::from([
                ("governed_construct_present".to_string(), 0.90),
                ("claims_exception".to_string(), 0.05),
                ("construct_added_or_modified_by_diff".to_string(), 0.85),
                ("construct_removed_by_diff".to_string(), 0.75),
                ("companion_obligation_triggered_by_diff".to_string(), 0.90),
            ]);
            for (path, add_mod, removed, companion) in [
                ("src/added.rs", 0.85, 0.05, 0.03),
                ("src/removed.rs", 0.04, 0.75, 0.02),
                ("src/companion.rs", 0.03, 0.02, 0.90),
                ("src/untouched.rs", 0.08, 0.05, 0.04),
            ] {
                scores.insert(format!("file_construct_present:{path}"), 0.90);
                scores.insert(format!("file_claims_exception:{path}"), 0.05);
                scores.insert(
                    format!("file_construct_added_or_modified_by_diff:{path}"),
                    add_mod,
                );
                scores.insert(format!("file_construct_removed_by_diff:{path}"), removed);
                scores.insert(
                    format!("file_companion_obligation_triggered_by_diff:{path}"),
                    companion,
                );
            }

            let provider = StubDismissProvider { scores };
            let result =
                execute_dismiss(&DismissOptions::default(), caseload, &workspace, &provider)
                    .expect("dismiss succeeds");
            let dismissal = result.dismissal.expect("dismissal populated");
            let case = &dismissal.cases[".canons/rule.canon.md"];

            assert_eq!(
                case.exhibits["src/added.rs"].disposition,
                ExhibitDisposition::Retained
            );
            assert_eq!(
                case.exhibits["src/added.rs"].diff_triggered_score,
                Some(0.85)
            );
            assert_eq!(
                case.exhibits["src/removed.rs"].disposition,
                ExhibitDisposition::Retained
            );
            assert_eq!(
                case.exhibits["src/removed.rs"].diff_triggered_score,
                Some(0.75)
            );
            assert_eq!(
                case.exhibits["src/companion.rs"].disposition,
                ExhibitDisposition::Retained
            );
            assert_eq!(
                case.exhibits["src/companion.rs"].diff_triggered_score,
                Some(0.90)
            );
            assert_eq!(
                case.exhibits["src/untouched.rs"].disposition,
                ExhibitDisposition::Dismissed
            );
            assert_eq!(
                case.exhibits["src/untouched.rs"].dismissal_reason,
                Some(DismissalReason::DiffUnaffected)
            );
            assert_eq!(
                case.exhibits["src/untouched.rs"].diff_triggered_score,
                Some(0.08)
            );
        }

        #[test]
        fn test_requires_all_three_diff_nouls_on_diff_filing() {
            let canon_src = "# Demo\n\nCode MUST stay clean.\n";
            for missing_key in [
                "construct_added_or_modified_by_diff",
                "construct_removed_by_diff",
                "companion_obligation_triggered_by_diff",
            ] {
                let (caseload, workspace) = base_fixture(canon_src, &["src/demo.rs"]);
                let provider = CapturingDismissProvider {
                    scores: BTreeMap::new(),
                    omit_keys: std::collections::BTreeSet::from([missing_key.to_string()]),
                    captured_questions: std::sync::Mutex::new(Vec::new()),
                };

                let err =
                    execute_dismiss(&DismissOptions::default(), caseload, &workspace, &provider)
                        .expect_err("missing diff-affected noul must fail");
                assert!(err.to_string().contains(missing_key));
            }
        }
    }
}
