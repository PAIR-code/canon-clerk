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

//! Core domain execution engine for the `trial` Caseload DAG stage
//! (`docs/architecture/nodes/trial.md`).

mod decision;
mod prompts;
mod tiler;

use crate::canon::Canon;
use crate::caseload::{
    CanonTrialAssessment, Caseload, CaseloadTrial, DEFAULT_GOOGLE_DISCRIMINATOR_MODEL,
    DEFAULT_LOCAL_DISCRIMINATOR_MODEL, DEFAULT_TRIAL_CLEAR_THRESHOLD, DEFAULT_TRIAL_FAIL_THRESHOLD,
    DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL, ExhibitAssessment, TrialDisposition,
    TrialEscalationReason, TrialOrigin, TrialThresholdBand, normalize_trial_score,
};
use crate::configure::is_discriminative_model;
use crate::discover::WorkspaceSnapshot;
use crate::provider::{
    DEFAULT_GENERATION_TIMEOUT, StructuredModelProvider, default_concurrency_for_model,
};
use crate::spans::DEFAULT_DIFF_HEAD_LINES;
use decision::{DiscriminativeTrialParams, execute_discriminative_trial};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::num::NonZeroUsize;
use std::time::Duration;

pub use crate::caseload::{
    DEFAULT_TRIAL_CLEAR_THRESHOLD as TRIAL_CLEAR_THRESHOLD_DEFAULT,
    DEFAULT_TRIAL_FAIL_THRESHOLD as TRIAL_FAIL_THRESHOLD_DEFAULT,
};

/// Default maximum concurrent in-flight per-case trial calls during `trial`.
pub const DEFAULT_TRIAL_MAX_CONCURRENT_CALLS: usize = 4;

/// Environment variable name for overriding `--trial-clear-threshold`.
pub const ENV_TRIAL_CLEAR_THRESHOLD: &str = "CANON_CLERK_TRIAL_CLEAR_THRESHOLD";

/// Environment variable name for overriding `--trial-fail-threshold`.
pub const ENV_TRIAL_FAIL_THRESHOLD: &str = "CANON_CLERK_TRIAL_FAIL_THRESHOLD";

/// Environment variable name for overriding `--trial-concurrency`.
pub const ENV_TRIAL_CONCURRENCY: &str = "CANON_CLERK_TRIAL_CONCURRENCY";

/// Domain input parameters for executing the `trial` pipeline stage.
#[derive(Debug, Clone, PartialEq)]
pub struct TrialOptions {
    /// Resolved discriminative `<provider>:<model>` specifier for `trial`.
    pub model: String,
    /// Affirmative dual-noul threshold band (`clear_threshold`, `fail_threshold`).
    pub thresholds: TrialThresholdBand,
    /// Per-request timeout ceiling.
    pub timeout: Duration,
    /// Optional maximum concurrent in-flight per-case calls (`>= 1`); when omitted (`None`),
    /// falls back to the active model class's default concurrency ceiling (`DEFAULT_TRIAL_MAX_CONCURRENT_CALLS`).
    pub max_concurrent_calls: Option<NonZeroUsize>,
    /// Post-image head-context line budget for modified diff exhibits (`0` disables).
    pub diff_head_lines: usize,
}

impl Default for TrialOptions {
    fn default() -> Self {
        Self {
            model: DEFAULT_GOOGLE_DISCRIMINATOR_MODEL.to_string(),
            thresholds: TrialThresholdBand {
                clear_threshold: DEFAULT_TRIAL_CLEAR_THRESHOLD,
                fail_threshold: DEFAULT_TRIAL_FAIL_THRESHOLD,
            },
            timeout: DEFAULT_GENERATION_TIMEOUT,
            max_concurrent_calls: None,
            diff_head_lines: DEFAULT_DIFF_HEAD_LINES,
        }
    }
}

/// Domain errors produced during `trial` execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrialError {
    /// Configured threshold is non-finite or outside `[0.0, 1.0]`.
    InvalidThreshold { detail: String },
    /// Case-or-Controversy violation: `.intake` is missing from the incoming `Caseload`.
    MissingIntake,
    /// Prerequisite `.discovery` namespace is missing from the incoming `Caseload`.
    MissingDiscovery,
    /// Upstream `.validation` recorded one or more candidate canon lint errors.
    ValidationFailed,
    /// Prerequisite `.evidence` namespace is missing from the incoming `Caseload`.
    MissingEvidence,
    /// Direct prerequisite `.vetting` namespace is missing from the incoming `Caseload`.
    MissingVetting,
    /// A generative model was configured on `trial` instead of a discriminative `Noul` model.
    UnsupportedGenerativeModel { specifier: String },
    /// A contested canon listed in `.vetting.contested_cases` is absent from the workspace snapshot.
    MissingActiveCanon { canon_ref: String },
    /// Model provider returned a transport, HTTP, block, or schema decoding error.
    Provider(crate::provider::ProviderError),
}

impl fmt::Display for TrialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidThreshold { detail } => write!(
                f,
                "Invalid trial threshold: {detail}.\n  \
                 Hint: Pass finite values in [0.0, 1.0] via `--trial-clear-threshold` / `--trial-fail-threshold` \
                 (or `{ENV_TRIAL_CLEAR_THRESHOLD}` / `{ENV_TRIAL_FAIL_THRESHOLD}`; defaults: `0.80` / `0.80`)."
            ),
            Self::MissingIntake => write!(
                f,
                "Discriminative trial (`trial`) requires an underlying filing in `.intake` (Case-or-Controversy invariant).\n  \
                 Hint: Pipe a diff (`--diff -`), specify target paths (`src/...`, `-`, `--all-targets`), \
                 or pass `--caseload <PATH|->` with `.intake` populated."
            ),
            Self::MissingDiscovery => write!(
                f,
                "Discriminative trial (`trial`) requires a resolved `.discovery` namespace.\n  \
                 Hint: Run `canon-clerk discover` first or invoke `canon-clerk trial` with a filing source."
            ),
            Self::ValidationFailed => write!(
                f,
                "Cannot execute `trial` because one or more candidate canons failed static validation.\n  \
                 Hint: Run `canon-clerk validate` to inspect and repair malformed candidate canons."
            ),
            Self::MissingEvidence => write!(
                f,
                "Discriminative trial (`trial`) requires a resolved `.evidence` namespace from `admit`.\n  \
                 Hint: Run `canon-clerk admit` first or invoke `canon-clerk trial` directly to execute upstream stages."
            ),
            Self::MissingVetting => write!(
                f,
                "Discriminative trial (`trial`) requires a resolved `.vetting` namespace from `vet`.\n  \
                 Hint: Run `canon-clerk vet` first or invoke `canon-clerk trial` directly to execute upstream stages."
            ),
            Self::UnsupportedGenerativeModel { specifier } => write!(
                f,
                "Generative model `{specifier}` cannot be used for `trial` \
                 (`trial` requires a discriminative `Noul` decision model).\n  \
                 Hint: Configure a discriminator on `--trial-model` such as `{DEFAULT_GOOGLE_DISCRIMINATOR_MODEL}`, \
                 `{DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL}`, or `{DEFAULT_LOCAL_DISCRIMINATOR_MODEL}`."
            ),
            Self::MissingActiveCanon { canon_ref } => write!(
                f,
                "Contested canon `{canon_ref}` referenced in `.vetting.contested_cases` was not found in the workspace snapshot.\n  \
                 Hint: Re-run `canon-clerk vet` or `canon-clerk trial` against the current workspace."
            ),
            Self::Provider(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for TrialError {}

pub(super) struct PreparedTrialCase<'a> {
    pub(super) canon_ref: String,
    pub(super) canon: &'a Canon,
    pub(super) origin: TrialOrigin,
    pub(super) admitted_exhibits: Vec<&'a ExhibitAssessment>,
}

fn validate_trial_options(options: &TrialOptions) -> Result<TrialThresholdBand, TrialError> {
    let clear_threshold = normalize_trial_score(options.thresholds.clear_threshold)
        .map_err(|detail| TrialError::InvalidThreshold { detail })?;
    let fail_threshold = normalize_trial_score(options.thresholds.fail_threshold)
        .map_err(|detail| TrialError::InvalidThreshold { detail })?;
    Ok(TrialThresholdBand {
        clear_threshold,
        fail_threshold,
    })
}

fn prepare_contested_cases<'a>(
    vet_contested_set: &BTreeSet<&str>,
    dismiss_escalated_set: &BTreeSet<&str>,
    vetting: &'a crate::caseload::CaseloadVetting,
    evidence: &'a crate::caseload::CaseloadEvidence,
    workspace: &'a WorkspaceSnapshot,
) -> Result<Vec<PreparedTrialCase<'a>>, TrialError> {
    let mut prepared_cases = Vec::with_capacity(vet_contested_set.len());
    for canon_ref in vet_contested_set {
        let canon =
            workspace
                .canons
                .get(*canon_ref)
                .ok_or_else(|| TrialError::MissingActiveCanon {
                    canon_ref: (*canon_ref).to_string(),
                })?;
        let origin = if dismiss_escalated_set.contains(canon_ref) {
            TrialOrigin::Both
        } else {
            TrialOrigin::VetContested
        };
        let contested_subset: Option<BTreeSet<&str>> = vetting
            .cases
            .get(*canon_ref)
            .filter(|a| !a.contested_exhibits.is_empty())
            .map(|a| a.contested_exhibits.iter().map(String::as_str).collect());

        let admitted_exhibits: Vec<&ExhibitAssessment> = evidence
            .exhibits
            .get(*canon_ref)
            .map(|list| {
                list.iter()
                    .filter(|e| {
                        e.admissibility_status == crate::caseload::AdmissibilityStatus::Admitted
                    })
                    .filter(|e| {
                        crate::audit::is_metadata_plane_id(&e.file_path)
                            || contested_subset
                                .as_ref()
                                .is_none_or(|sub| sub.contains(e.file_path.as_str()))
                    })
                    .collect()
            })
            .unwrap_or_default();

        prepared_cases.push(PreparedTrialCase {
            canon_ref: (*canon_ref).to_string(),
            canon,
            origin,
            admitted_exhibits,
        });
    }
    Ok(prepared_cases)
}

/// Executes the pure `trial` domain stage against an in-memory [`WorkspaceSnapshot`] and
/// hexagonal [`StructuredModelProvider`] (`docs/architecture/nodes/trial.md` §4).
///
/// # Errors
///
/// Returns [`TrialError`] if thresholds are invalid, required upstream namespaces are missing,
/// static validation failed, a generative model was configured, a contested canon is missing
/// from `workspace`, or the underlying provider fails.
pub fn execute_trial(
    options: &TrialOptions,
    caseload: Caseload,
    workspace: &WorkspaceSnapshot,
    provider: &dyn StructuredModelProvider,
) -> Result<Caseload, TrialError> {
    let band = validate_trial_options(options)?;

    if caseload.trial.is_some() {
        return Ok(caseload);
    }

    let intake = caseload.intake.as_ref().ok_or(TrialError::MissingIntake)?;
    let discovery = caseload
        .discovery
        .as_ref()
        .ok_or(TrialError::MissingDiscovery)?;

    if caseload.validation.as_ref().is_some_and(|v| v.has_errors) {
        return Err(TrialError::ValidationFailed);
    }

    let evidence = caseload
        .evidence
        .as_ref()
        .ok_or(TrialError::MissingEvidence)?;
    let vetting = caseload
        .vetting
        .as_ref()
        .ok_or(TrialError::MissingVetting)?;

    let dismiss_escalated_set: BTreeSet<&str> = caseload
        .dismissal
        .as_ref()
        .map(|dm| dm.escalated_cases.iter().map(String::as_str).collect())
        .unwrap_or_default();
    let vet_contested_set: BTreeSet<&str> =
        vetting.contested_cases.iter().map(String::as_str).collect();

    let mut cases: BTreeMap<String, CanonTrialAssessment> = BTreeMap::new();

    // Direct passthrough for pure `dismiss.escalated` cases (zero `trial` model calls, empty anchors).
    for &canon_ref in &dismiss_escalated_set {
        if !vet_contested_set.contains(canon_ref) {
            cases.insert(
                canon_ref.to_string(),
                CanonTrialAssessment {
                    trial_summary:
                        "Passed through from `dismiss` (`unsanctioned_exception`) for full exception adjudication in `audit`."
                            .to_string(),
                    disposition: TrialDisposition::Escalated,
                    origin: TrialOrigin::DismissEscalated,
                    escalation_reason: Some(TrialEscalationReason::UnsanctionedException),
                    compliant_score: None,
                    violates_score: None,
                    anchors: Vec::new(),
                },
            );
        }
    }

    if vet_contested_set.is_empty() {
        let trial = CaseloadTrial::from_cases(cases).with_thresholds(band);
        return Ok(caseload.with_trial(trial));
    }

    if !is_discriminative_model(&options.model) {
        return Err(TrialError::UnsupportedGenerativeModel {
            specifier: options.model.clone(),
        });
    }

    let prepared_cases = prepare_contested_cases(
        &vet_contested_set,
        &dismiss_escalated_set,
        vetting,
        evidence,
        workspace,
    )?;

    let concurrency_limit = options
        .max_concurrent_calls
        .map(NonZeroUsize::get)
        .unwrap_or_else(|| {
            default_concurrency_for_model(&options.model, DEFAULT_TRIAL_MAX_CONCURRENT_CALLS).max(1)
        });

    let params = DiscriminativeTrialParams {
        trial_model: &options.model,
        thresholds: band,
        concurrency_limit,
        timeout: options.timeout,
        diff_head_lines: options.diff_head_lines,
        intake,
        discovery,
        workspace,
    };

    let evaluated = execute_discriminative_trial(&prepared_cases, &params, provider)?;
    cases.extend(evaluated);

    let trial = CaseloadTrial::from_cases(cases).with_thresholds(band);
    Ok(caseload.with_trial(trial))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canon::{ParseCanonOptions, parse_canon};
    use crate::caseload::{
        AdmissibilityStatus, CanonDismissalAssessment, CanonVettingAssessment,
        CaseDismissalDisposition, CaseloadDiscovery, CaseloadDismissal, CaseloadEvidence,
        CaseloadIntake, CaseloadValidation, CaseloadVetting, DiscoveryMode, ExhibitAssessment,
        FileArtifact, FileChangeStatus, VettingStatus,
    };
    use crate::provider::{
        DecisionRequest, DecisionResponse, GenerationRequest, GenerationResponse, ProviderError,
        TokenUsage,
    };
    use std::sync::Mutex;

    struct ScriptedTrialProvider {
        responses: Mutex<BTreeMap<String, BTreeMap<String, f64>>>,
    }

    impl ScriptedTrialProvider {
        fn new(entries: Vec<(&str, Vec<(&str, f64)>)>) -> Self {
            let mut map = BTreeMap::new();
            for (needle, scores) in entries {
                let score_map = scores
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), v))
                    .collect();
                map.insert(needle.to_string(), score_map);
            }
            Self {
                responses: Mutex::new(map),
            }
        }
    }

    impl StructuredModelProvider for ScriptedTrialProvider {
        fn generate_structured(
            &self,
            _request: &GenerationRequest,
        ) -> Result<GenerationResponse, ProviderError> {
            unreachable!("trial never calls generative provider")
        }

        fn evaluate_decisions(
            &self,
            request: &DecisionRequest,
        ) -> Result<DecisionResponse, ProviderError> {
            let guard = self.responses.lock().expect("lock");
            let mut out = BTreeMap::new();
            for (needle, scripted) in guard.iter() {
                if request.state.contains(needle) {
                    for key in request.questions.keys() {
                        if let Some(&v) = scripted.get(key) {
                            out.insert(key.clone(), v);
                        }
                    }
                    break;
                }
            }
            Ok(DecisionResponse {
                scores: out,
                usage: TokenUsage::default(),
                latency: Duration::from_millis(5),
                resolved_model: "gemini-decision-2".to_string(),
            })
        }
    }

    fn build_test_workspace() -> WorkspaceSnapshot {
        let mut ws = WorkspaceSnapshot::default();
        for (id, body) in [
            ("canon/clear.canon.md", "# Clear Rule\nMust stay clear."),
            ("canon/fail.canon.md", "# Fail Rule\nMust not call bar()."),
            (
                "canon/escalate.canon.md",
                "# Escalate Rule\nAmbiguous rule.",
            ),
            (
                "canon/dismissed.canon.md",
                "# Dismissed Rule\nException rule.",
            ),
        ] {
            let canon = parse_canon(body, &ParseCanonOptions::default()).expect("parse");
            ws.canons.insert(id.to_string(), canon);
        }
        ws.file_contents.insert(
            "src/lib.rs".to_string(),
            "// Leading comment\nfn foo() {\n    bar();\n}\n\nfn baz() {}\n".to_string(),
        );
        ws
    }

    fn build_workspace_and_caseload() -> (WorkspaceSnapshot, Caseload) {
        let patch = "\
@@ -1,3 +1,6 @@
+// Leading comment
+fn foo() {
+    bar();
+}
+
+fn baz() {}
";
        let ws = build_test_workspace();

        let mut diffs = BTreeMap::new();
        diffs.insert(
            "src/lib.rs".to_string(),
            FileArtifact {
                path: "src/lib.rs".to_string(),
                status: FileChangeStatus::Modified,
                previous_path: None,
                lines_added: 6,
                lines_deleted: 0,
                patch: Some(patch.to_string()),
                patch_omission_reason: None,
                content: None,
                content_omission_reason: None,
            },
        );
        let intake = CaseloadIntake {
            diffs,
            ..CaseloadIntake::default()
        };

        let mut exhibits = BTreeMap::new();
        for id in [
            "canon/clear.canon.md",
            "canon/fail.canon.md",
            "canon/escalate.canon.md",
            "canon/dismissed.canon.md",
        ] {
            exhibits.insert(
                id.to_string(),
                vec![ExhibitAssessment {
                    file_path: "src/lib.rs".to_string(),
                    admissibility_summary: "admitted".to_string(),
                    admissibility_score: 0.95,
                    admissibility_status: AdmissibilityStatus::Admitted,
                    chunks: Vec::new(),
                }],
            );
        }

        let mut dismissal_cases = BTreeMap::new();
        dismissal_cases.insert(
            "canon/dismissed.canon.md".to_string(),
            CanonDismissalAssessment {
                dismissal_summary: "unsanctioned exception".to_string(),
                disposition: CaseDismissalDisposition::Escalated,
                dismissal_reason: None,
                matched_exception_clause: None,
                construct_present_score: Some(0.95),
                diff_triggered_score: None,
                exception_claim_score: Some(0.92),
                exception_satisfied_score: None,
                exception_clauses: Vec::new(),
                exhibits: BTreeMap::new(),
                dismissed_exhibits: Vec::new(),
                retained_exhibits: Vec::new(),
                escalated_exhibits: vec!["src/lib.rs".to_string()],
            },
        );

        let mut vetting_cases = BTreeMap::new();
        for id in [
            "canon/clear.canon.md",
            "canon/fail.canon.md",
            "canon/escalate.canon.md",
        ] {
            vetting_cases.insert(
                id.to_string(),
                CanonVettingAssessment {
                    vetting_summary: "contested".to_string(),
                    vetting_score: 0.40,
                    evidence_sufficient_score: Some(0.90),
                    revet_outcome: None,
                    vetting_status: VettingStatus::Contested,
                    exhibit_scores: BTreeMap::new(),
                    contested_exhibits: vec!["src/lib.rs".to_string()],
                    contested_spans: Vec::new(),
                },
            );
        }

        let caseload = Caseload::new()
            .with_intake(intake)
            .with_discovery(CaseloadDiscovery {
                mode: DiscoveryMode::Triggered,
                target_files: vec!["src/lib.rs".to_string()],
                candidate_canons: ws.canons.keys().cloned().collect(),
                ..CaseloadDiscovery::default()
            })
            .with_validation(CaseloadValidation::default())
            .with_evidence(CaseloadEvidence::from_exhibits(exhibits))
            .with_dismissal(CaseloadDismissal::from_cases(dismissal_cases))
            .with_vetting(CaseloadVetting::from_cases(vetting_cases));

        (ws, caseload)
    }

    mod execute_trial_routing_and_localization {
        use super::*;

        #[test]
        fn test_execute_trial_routes_dispositions_localizes_anchors_and_passes_through_dismiss() {
            let (ws, caseload) = build_workspace_and_caseload();
            let provider = ScriptedTrialProvider::new(vec![
                ("Clear Rule", vec![("compliant", 0.92), ("violates", 0.06)]),
                (
                    "Fail Rule",
                    vec![
                        ("compliant", 0.08),
                        ("violates", 0.94),
                        ("span_violates:S1", 0.95),
                        ("span_violates:S2", 0.12),
                    ],
                ),
                (
                    "Escalate Rule",
                    vec![("compliant", 0.45), ("violates", 0.50)],
                ),
            ]);

            let out = execute_trial(&TrialOptions::default(), caseload, &ws, &provider)
                .expect("execute_trial");
            let trial = out.trial.expect(".trial populated");

            assert_eq!(trial.cleared_cases, vec!["canon/clear.canon.md"]);
            assert_eq!(trial.failed_cases, vec!["canon/fail.canon.md"]);
            assert_eq!(
                trial.escalated_cases,
                vec!["canon/dismissed.canon.md", "canon/escalate.canon.md"]
            );

            let failed = &trial.cases["canon/fail.canon.md"];
            assert_eq!(failed.anchors.len(), 1);
            assert_eq!(failed.anchors[0].path, "src/lib.rs");
            assert_eq!(
                (failed.anchors[0].start_line, failed.anchors[0].end_line),
                (1, 4)
            );
            assert_eq!(failed.anchors[0].violation_score, 0.95);

            let dismissed = &trial.cases["canon/dismissed.canon.md"];
            assert_eq!(dismissed.origin, TrialOrigin::DismissEscalated);
            assert_eq!(
                dismissed.escalation_reason,
                Some(TrialEscalationReason::UnsanctionedException)
            );
            assert!(dismissed.anchors.is_empty());
        }
    }
}
