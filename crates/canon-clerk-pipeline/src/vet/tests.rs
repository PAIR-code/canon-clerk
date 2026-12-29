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

use super::*;
use crate::canon::ParseCanonOptions;
use crate::caseload::{
    AdmissibilityStatus, CanonDismissalAssessment, CaseDismissalDisposition, CaseloadDiscovery,
    CaseloadDismissal, CaseloadEvidence, CaseloadIntake, DEFAULT_GOOGLE_GENERATOR_MODEL,
    DiscoveryMode, DismissalReason, ExhibitAssessment, FileArtifact, FileChangeStatus,
    VettingRevetOutcome, VettingStatus,
};
use crate::provider::{
    DecisionRequest, DecisionResponse, GenerationRequest, GenerationResponse, TokenUsage,
};
use std::collections::BTreeMap;
use std::sync::Mutex;

struct StubVetProvider {
    scores: BTreeMap<String, f64>,
    revet_scores: Option<BTreeMap<String, f64>>,
    requests: Mutex<Vec<DecisionRequest>>,
}

impl StubVetProvider {
    fn new(scores: BTreeMap<String, f64>) -> Self {
        Self {
            scores,
            revet_scores: None,
            requests: Mutex::new(Vec::new()),
        }
    }

    fn with_revet(scores: BTreeMap<String, f64>, revet_scores: BTreeMap<String, f64>) -> Self {
        Self {
            scores,
            revet_scores: Some(revet_scores),
            requests: Mutex::new(Vec::new()),
        }
    }
}

impl StructuredModelProvider for StubVetProvider {
    fn generate_structured(
        &self,
        _request: &GenerationRequest,
    ) -> Result<GenerationResponse, ProviderError> {
        unreachable!("vet never calls generate_structured")
    }

    fn evaluate_decisions(
        &self,
        request: &DecisionRequest,
    ) -> Result<DecisionResponse, ProviderError> {
        let call_idx = {
            let mut reqs = self.requests.lock().expect("lock");
            reqs.push(request.clone());
            reqs.len() - 1
        };
        let active_map = if call_idx > 0
            && let Some(ref rev) = self.revet_scores
        {
            rev
        } else {
            &self.scores
        };
        let mut out = BTreeMap::new();
        for key in request.questions.keys() {
            let score = active_map.get(key).copied().unwrap_or(0.95);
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

fn sample_fixture(files: &[&str]) -> (Caseload, WorkspaceSnapshot) {
    let canon_ref = ".canons/rule.canon.md".to_string();
    let canon = crate::canon::parse_canon(
        "# No Unwrap\n\nCode MUST NOT call `.unwrap()`.\n",
        &ParseCanonOptions::default(),
    )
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

mod guardrails {
    use super::*;

    #[test]
    fn test_vet_rejects_generative_model() {
        let (caseload, workspace) = sample_fixture(&["src/a.rs"]);
        let provider = StubVetProvider::new(BTreeMap::new());
        let err = execute_vet(
            &VetOptions {
                model: DEFAULT_GOOGLE_GENERATOR_MODEL.to_string(),
                ..VetOptions::default()
            },
            caseload,
            &workspace,
            &provider,
        )
        .expect_err("generative model rejected");
        assert!(matches!(err, VetError::UnsupportedGenerativeModel { .. }));
    }
}

mod merits_vetting {
    use super::*;

    #[test]
    fn test_vet_merits_clearance_and_partial_file_contestation() {
        let (caseload, workspace) = sample_fixture(&["src/clean.rs", "src/bad.rs"]);
        let mut scores = BTreeMap::new();
        scores.insert("compliant".to_string(), 0.30);
        scores.insert("evidence_sufficient".to_string(), 0.95);
        scores.insert("file:src/clean.rs".to_string(), 0.95);
        scores.insert("file:src/bad.rs".to_string(), 0.25);

        let provider = StubVetProvider::new(scores);
        let out = execute_vet(&VetOptions::default(), caseload, &workspace, &provider)
            .expect("vet succeeds");
        let vetting = out.vetting.expect("vetting populated");
        assert_eq!(vetting.contested_cases, vec![".canons/rule.canon.md"]);
        let case = &vetting.cases[".canons/rule.canon.md"];
        assert_eq!(case.vetting_status, VettingStatus::Contested);
        assert_eq!(case.contested_exhibits, vec!["src/bad.rs"]);
        let reqs = provider.requests.lock().expect("lock");
        assert_eq!(reqs.len(), 1);
        assert!(reqs[0].questions.contains_key("compliant"));
        assert!(reqs[0].questions.contains_key("evidence_sufficient"));
        assert!(!reqs[0].questions.contains_key("claims_exception"));
        assert!(!reqs[0].questions.contains_key("governed_construct_present"));
        assert!(!reqs[0].questions.contains_key("diff_triggered"));
    }

    #[test]
    fn test_vet_promotes_to_enriched_revet_when_evidence_insufficient() {
        let (caseload, workspace) = sample_fixture(&["src/a.rs"]);
        let mut initial = BTreeMap::new();
        initial.insert("compliant".to_string(), 0.90);
        initial.insert("evidence_sufficient".to_string(), 0.20);
        initial.insert("file:src/a.rs".to_string(), 0.90);

        let mut revet = BTreeMap::new();
        revet.insert("compliant".to_string(), 0.94);
        revet.insert("file:src/a.rs".to_string(), 0.94);

        let provider = StubVetProvider::with_revet(initial, revet);
        let out = execute_vet(&VetOptions::default(), caseload, &workspace, &provider)
            .expect("vet succeeds");
        let vetting = out.vetting.expect("vetting");
        let case = &vetting.cases[".canons/rule.canon.md"];
        assert_eq!(case.vetting_status, VettingStatus::Vetted);
        assert_eq!(case.revet_outcome, Some(VettingRevetOutcome::Cleared));
        assert_eq!(provider.requests.lock().expect("lock").len(), 2);
    }
}

mod dismissal_handoff {
    use super::*;

    #[test]
    fn test_vet_consumes_only_dismissal_retained_cases_and_exhibits() {
        let (caseload, workspace) = sample_fixture(&["src/dismissed.rs", "src/retained.rs"]);
        let mut dismissal_cases = BTreeMap::new();
        dismissal_cases.insert(
            ".canons/rule.canon.md".to_string(),
            CanonDismissalAssessment {
                dismissal_summary: "1 retained, 1 dismissed.".to_string(),
                disposition: CaseDismissalDisposition::Retained,
                dismissal_reason: None,
                matched_exception_clause: None,
                construct_present_score: Some(0.9),
                diff_triggered_score: Some(0.9),
                exception_claim_score: Some(0.05),
                exception_satisfied_score: None,
                exception_clauses: Vec::new(),
                exhibits: BTreeMap::new(),
                dismissed_exhibits: vec!["src/dismissed.rs".to_string()],
                retained_exhibits: vec!["src/retained.rs".to_string()],
                escalated_exhibits: Vec::new(),
            },
        );
        let caseload = caseload.with_dismissal(CaseloadDismissal::from_cases(dismissal_cases));
        let provider = StubVetProvider::new(BTreeMap::new());
        let out = execute_vet(&VetOptions::default(), caseload, &workspace, &provider)
            .expect("vet succeeds");
        let vetting = out.vetting.expect("vetting");
        assert_eq!(vetting.vetted_cases, vec![".canons/rule.canon.md"]);
        let reqs = provider.requests.lock().expect("lock");
        assert!(reqs[0].questions.contains_key("file:src/retained.rs"));
        assert!(!reqs[0].questions.contains_key("file:src/dismissed.rs"));

        let (caseload2, workspace2) = sample_fixture(&["src/dismissed.rs"]);
        let mut all_dismissed = BTreeMap::new();
        all_dismissed.insert(
            ".canons/rule.canon.md".to_string(),
            CanonDismissalAssessment {
                dismissal_summary: "Dismissed.".to_string(),
                disposition: CaseDismissalDisposition::Dismissed,
                dismissal_reason: Some(DismissalReason::ConstructAbsent),
                matched_exception_clause: None,
                construct_present_score: Some(0.05),
                diff_triggered_score: None,
                exception_claim_score: Some(0.02),
                exception_satisfied_score: None,
                exception_clauses: Vec::new(),
                exhibits: BTreeMap::new(),
                dismissed_exhibits: vec!["src/dismissed.rs".to_string()],
                retained_exhibits: Vec::new(),
                escalated_exhibits: Vec::new(),
            },
        );
        let caseload2 = caseload2.with_dismissal(CaseloadDismissal::from_cases(all_dismissed));
        let zero_provider = StubVetProvider::new(BTreeMap::new());
        let out2 = execute_vet(
            &VetOptions::default(),
            caseload2,
            &workspace2,
            &zero_provider,
        )
        .expect("vet short-circuits");
        assert!(zero_provider.requests.lock().expect("lock").is_empty());
        assert!(out2.vetting.expect("vetting").cases.is_empty());
    }
}
