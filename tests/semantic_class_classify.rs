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

use canon_clerk::canon::{ParseCanonOptions, parse_canon};
use canon_clerk::caseload::{
    Caseload, CaseloadIntake, FileArtifact, FileChangeStatus, WorkspaceState,
};
use canon_clerk::classify::{ClassifyOptions, execute_classify};
use canon_clerk::discover::{DiscoverOptions, WorkspaceSnapshot, execute_discover};
use canon_clerk::docket::{DocketOptions, execute_docket};
use canon_clerk::policy::{FileTypeCatalog, PathPolicyEntryError, SemanticClassCatalog};
use canon_clerk::provider::{
    DecisionRequest, DecisionResponse, GenerationRequest, GenerationResponse, ProviderError,
    StructuredModelProvider, TokenUsage,
};
use canon_clerk::report::{build_report_model, render_html, render_markdown};
use canon_clerk::validate::lint_canon_source;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};

struct MockDecisionProvider {
    calls: AtomicUsize,
    scores_by_file: BTreeMap<String, BTreeMap<String, f64>>,
    docket_score: f64,
}

impl MockDecisionProvider {
    fn new(scores_by_file: BTreeMap<String, BTreeMap<String, f64>>) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            scores_by_file,
            docket_score: 0.9,
        }
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl StructuredModelProvider for MockDecisionProvider {
    fn generate_structured(
        &self,
        request: &GenerationRequest,
    ) -> Result<GenerationResponse, ProviderError> {
        Err(ProviderError::MalformedResponse {
            model_specifier: request.model_specifier.clone(),
            reason: "mock provider only supports evaluate_decisions".to_string(),
        })
    }

    fn evaluate_decisions(
        &self,
        request: &DecisionRequest,
    ) -> Result<DecisionResponse, ProviderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let mut out = BTreeMap::new();
        for key in request.questions.keys() {
            let mut score = self.docket_score;
            for (file, file_scores) in &self.scores_by_file {
                if request.state.contains(&format!("File Path: {file}")) {
                    score = file_scores.get(key).copied().unwrap_or(0.0);
                    break;
                }
            }
            out.insert(key.clone(), score);
        }
        Ok(DecisionResponse {
            scores: out,
            resolved_model: request.model_specifier.clone(),
            usage: TokenUsage::default(),
            latency: std::time::Duration::from_millis(1),
        })
    }
}

fn make_canon(path: &str, raw: &str) -> canon_clerk::canon::Canon {
    let opts = ParseCanonOptions::with_source_ref(path.to_string());
    parse_canon(raw, &opts).expect("valid canon")
}

mod validation_and_catalog {
    use super::*;

    #[test]
    fn validate_accepts_valid_semantic_class_and_rejects_unknown_or_binary() {
        let valid = "---\ntrigger-policy-chain:\n  - deny: all\n    semantic-class: audience:ai\n  - allow: all\n    file-type: prose\n---\nProse MUST use clear human prose.\n";
        let res = lint_canon_source(
            valid,
            &ParseCanonOptions::with_source_ref(".canons/docs/human-prose.canon.md"),
        );
        assert_eq!(
            res.error_count, 0,
            "unexpected errors: {:?}",
            res.diagnostics
        );

        let unknown = "---\ntrigger-policy-chain:\n  - allow: all\n    semantic-class: tutorial\n---\nTutorials MUST be hands-on.\n";
        let res_unknown = lint_canon_source(
            unknown,
            &ParseCanonOptions::with_source_ref(".canons/docs/tutorial.canon.md"),
        );
        assert!(res_unknown.error_count > 0);
        assert!(
            res_unknown
                .diagnostics
                .iter()
                .any(|d| d.message.contains("diataxis:tutorial")),
            "expected alias hint to diataxis:tutorial: {:?}",
            res_unknown.diagnostics
        );

        let binary_combo = "---\ntrigger-policy-chain:\n  - allow: all\n    content-class: binary\n    semantic-class: doc:spec\n---\nSpecs MUST be valid.\n";
        let res_bin = lint_canon_source(
            binary_combo,
            &ParseCanonOptions::with_source_ref(".canons/docs/bin-spec.canon.md"),
        );
        assert!(res_bin.error_count > 0);
        assert!(
            res_bin
                .diagnostics
                .iter()
                .any(|d| d.message.contains("unsatisfiable")),
            "expected unsatisfiable binary+semantic error: {:?}",
            res_bin.diagnostics
        );
    }

    #[test]
    fn file_types_catalog_forbids_semantic_class() {
        let yaml = r#"
file-types:
  my-tutorials:
    - allow: all
      semantic-class: diataxis:tutorial
"#;
        let err =
            FileTypeCatalog::parse(yaml).expect_err("semantic-class must fail in file-types.yaml");
        assert!(
            matches!(
                err,
                canon_clerk::policy::FileTypeCatalogError::InvalidRule {
                    error: PathPolicyEntryError::SemanticClassForbiddenInFileTypes,
                    ..
                }
            ),
            "unexpected error: {err:?}"
        );
    }
}

mod discovery_and_classification {
    use super::*;

    #[test]
    fn discover_resolves_polarity_uniform_suffix_deterministically_and_defers_mixed() {
        let uniform_canon = make_canon(
            ".canons/docs/uniform.canon.md",
            "---\ntrigger-policy-chain:\n  - allow: all\n    semantic-class: diataxis:tutorial\n  - allow: \"tutorials/**\"\n---\nTutorials MUST have steps.\n",
        );
        let mixed_canon = make_canon(
            ".canons/docs/mixed.canon.md",
            "---\ntrigger-policy-chain:\n  - deny: all\n    semantic-class: audience:ai\n  - allow: all\n    file-type: prose\n---\nHuman docs MUST be friendly.\n",
        );

        let mut canons = BTreeMap::new();
        canons.insert(".canons/docs/uniform.canon.md".to_string(), uniform_canon);
        canons.insert(".canons/docs/mixed.canon.md".to_string(), mixed_canon);

        let mut file_contents = BTreeMap::new();
        file_contents.insert(
            "tutorials/intro.md".to_string(),
            "# Intro Tutorial\nStep 1: Run cargo test.\n".to_string(),
        );

        let workspace = WorkspaceSnapshot {
            existing_files: BTreeSet::from(["tutorials/intro.md".to_string()]),
            canons,
            file_contents,
            policy_files: BTreeMap::new(),
            file_type_files: BTreeMap::new(),
            ..WorkspaceSnapshot::default()
        };

        let caseload = Caseload::new().with_intake(CaseloadIntake {
            target_paths: vec!["tutorials/intro.md".to_string()],
            ..CaseloadIntake::default()
        });

        let discovered = execute_discover(&DiscoverOptions::default(), caseload, &workspace)
            .expect("discover succeeds");
        let disc = discovered.discovery.as_ref().expect("discovery present");

        // Uniform canon resolved deterministically as Allow (not in pending_semantic_classes).
        assert!(
            !disc
                .pending_semantic_classes
                .contains_key(".canons/docs/uniform.canon.md"),
            "polarity-uniform suffix should not defer to classify"
        );
        // Mixed canon deferred with exact demanded slug `audience:ai`.
        assert_eq!(
            disc.pending_semantic_classes
                .get(".canons/docs/mixed.canon.md")
                .and_then(|m| m.get("tutorials/intro.md")),
            Some(&vec!["audience:ai".to_string()])
        );
    }

    fn build_prose_workspace_and_caseload() -> (WorkspaceSnapshot, Caseload) {
        let tutorial_canon = make_canon(
            ".canons/docs/tutorial-steps.canon.md",
            "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: prose\n    semantic-class: diataxis:tutorial\n---\nTutorials MUST have numbered steps.\n",
        );
        let human_canon = make_canon(
            ".canons/docs/human-only.canon.md",
            "---\ntrigger-policy-chain:\n  - deny: all\n    semantic-class: audience:ai\n  - allow: all\n    file-type: prose\n---\nHuman docs MUST include a quickstart.\n",
        );

        let mut canons = BTreeMap::new();
        canons.insert(
            ".canons/docs/tutorial-steps.canon.md".to_string(),
            tutorial_canon,
        );
        canons.insert(".canons/docs/human-only.canon.md".to_string(), human_canon);

        let mut file_contents = BTreeMap::new();
        file_contents.insert(
            "AGENTS.md".to_string(),
            "# AGENTS.md\nInstructions for AI coding assistants.\n".to_string(),
        );
        file_contents.insert(
            "docs/getting-started.md".to_string(),
            "# Getting Started\nStep 1: Install.\n".to_string(),
        );

        let workspace = WorkspaceSnapshot {
            existing_files: BTreeSet::from([
                "AGENTS.md".to_string(),
                "docs/getting-started.md".to_string(),
            ]),
            canons,
            file_contents,
            policy_files: BTreeMap::new(),
            file_type_files: BTreeMap::new(),
            ..WorkspaceSnapshot::default()
        };

        let mut diffs = BTreeMap::new();
        for path in ["AGENTS.md", "docs/getting-started.md"] {
            diffs.insert(
                path.to_string(),
                FileArtifact {
                    path: path.to_string(),
                    previous_path: None,
                    status: FileChangeStatus::Modified,
                    lines_added: 2,
                    lines_deleted: 0,
                    patch: None,
                    patch_omission_reason: None,
                    content: None,
                    content_omission_reason: None,
                },
            );
        }

        let caseload = Caseload::new().with_intake(CaseloadIntake {
            target_paths: vec![
                "AGENTS.md".to_string(),
                "docs/getting-started.md".to_string(),
            ],
            diffs,
            workspace_state: WorkspaceState::Head,
            ..CaseloadIntake::default()
        });
        (workspace, caseload)
    }

    #[test]
    fn classify_amortizes_scoring_prunes_canons_refolds_zero_call_and_feeds_docket_and_report() {
        let (workspace, caseload) = build_prose_workspace_and_caseload();

        let discovered = execute_discover(&DiscoverOptions::default(), caseload, &workspace)
            .expect("discover succeeds");

        let mut mock_scores = BTreeMap::new();
        mock_scores.insert(
            "AGENTS.md".to_string(),
            BTreeMap::from([
                ("audience:ai".to_string(), 0.92),
                ("diataxis:tutorial".to_string(), 0.05),
            ]),
        );
        mock_scores.insert(
            "docs/getting-started.md".to_string(),
            BTreeMap::from([
                ("audience:ai".to_string(), 0.12),
                ("diataxis:tutorial".to_string(), 0.65),
            ]),
        );
        let provider = MockDecisionProvider::new(mock_scores);

        let opts = ClassifyOptions {
            threshold: 0.50,
            ..ClassifyOptions::default()
        };
        let classified = execute_classify(&opts, discovered, &workspace, None, &provider)
            .expect("classify succeeds");

        // Amortized O(E): 2 exhibits × 2 canons = only 2 provider calls total (1 per exhibit)!
        assert_eq!(provider.call_count(), 2);

        let cls = classified
            .classification
            .as_ref()
            .expect("classification present");
        assert_eq!(cls.threshold, 0.50);
        // Both canons survive on docs/getting-started.md; AGENTS.md was pruned from both!
        assert_eq!(
            cls.active_exhibits.as_ref().map(|e| &e.files),
            Some(&vec!["docs/getting-started.md".to_string()])
        );
        assert_eq!(cls.candidate_canons.as_ref().map(Vec::len), Some(2));

        // Zero-call threshold re-folding: raising threshold to 0.75 drops tutorial-steps (0.65 < 0.75)
        // without making any additional provider calls!
        let higher_opts = ClassifyOptions {
            threshold: 0.75,
            ..ClassifyOptions::default()
        };
        let refolded = execute_classify(
            &higher_opts,
            classified.clone(),
            &workspace,
            None,
            &provider,
        )
        .expect("zero-call refold succeeds");
        assert_eq!(provider.call_count(), 2, "refold must make 0 model calls");
        let refolded_cls = refolded.classification.as_ref().expect("classification");
        assert_eq!(
            refolded_cls.candidate_canons.as_deref(),
            Some(&[".canons/docs/human-only.canon.md".to_string()][..])
        );

        // Downstream docket consumes refolded .classification (only 1 surviving canon!).
        let docketed = execute_docket(&DocketOptions::default(), refolded, &workspace, &provider)
            .expect("docket succeeds");
        let docket = docketed.docket.as_ref().expect("docket present");
        assert_eq!(docket.cases.len(), 1);
        assert!(
            docket
                .cases
                .contains_key(".canons/docs/human-only.canon.md")
        );

        assert_classify_report(&docketed);
    }

    fn assert_classify_report(docketed: &canon_clerk::caseload::Caseload) {
        // Report projects .classification into JSON, HTML Sankey, and Markdown sieve.
        let report_model = build_report_model(docketed, None);
        assert!(report_model.classification.is_some());
        assert_eq!(
            (
                report_model.funnel.classify_forwarded,
                report_model.funnel.classify_pruned,
            ),
            (Some(1), Some(1))
        );
        let html = render_html(&report_model);
        for needle in [">classify</text>", ">forwarded<", ">pruned<", "Pruned (1)"] {
            assert!(html.contains(needle), "HTML missing {needle}");
        }
        assert!(!html.contains("Semantic Exhibit Classification"));
        let md = render_markdown(&report_model);
        for needle in [
            "CL[\"classify<br/>1 forwarded\"]",
            "CP[\"Pruned<br/>semantic-class\"]",
        ] {
            assert!(md.contains(needle), "Markdown missing {needle}");
        }
        assert!(!md.contains("| `discover` | `classify` |"));
        assert!(!md.contains("Semantic Exhibit Classification"));
    }

    #[test]
    fn standalone_classify_scores_full_builtin_vocabulary_without_canons() {
        let mut file_contents = BTreeMap::new();
        file_contents.insert(
            "docs/adr-001.md".to_string(),
            "# ADR 001: Use Rust\n## Context\n## Decision\n## Consequences\n".to_string(),
        );
        let workspace = WorkspaceSnapshot {
            existing_files: BTreeSet::from(["docs/adr-001.md".to_string()]),
            canons: BTreeMap::new(),
            file_contents,
            policy_files: BTreeMap::new(),
            file_type_files: BTreeMap::new(),
            ..WorkspaceSnapshot::default()
        };
        let caseload = Caseload::new().with_intake(CaseloadIntake {
            target_paths: vec!["docs/adr-001.md".to_string()],
            ..CaseloadIntake::default()
        });
        let mut mock_scores = BTreeMap::new();
        mock_scores.insert(
            "docs/adr-001.md".to_string(),
            BTreeMap::from([("doc:adr".to_string(), 0.95)]),
        );
        let provider = MockDecisionProvider::new(mock_scores);

        let classified = execute_classify(
            &ClassifyOptions::default(),
            caseload,
            &workspace,
            None,
            &provider,
        )
        .expect("standalone classify succeeds");

        assert_eq!(provider.call_count(), 1);
        let cls = classified.classification.as_ref().expect("classification");
        assert!(cls.candidate_canons.is_none());
        let file_scores = cls.scores.get("docs/adr-001.md").expect("file scored");
        assert_eq!(
            file_scores.len(),
            SemanticClassCatalog::embedded().slugs().count()
        );
        assert_eq!(file_scores.get("doc:adr"), Some(&0.95));
    }
}
