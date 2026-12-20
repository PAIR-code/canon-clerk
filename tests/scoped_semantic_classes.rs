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
use canon_clerk::classify::{ClassifyError, ClassifyOptions, execute_classify};
use canon_clerk::discover::{DiscoverOptions, WorkspaceSnapshot, execute_discover};
use canon_clerk::provider::{
    DecisionRequest, DecisionResponse, GenerationRequest, GenerationResponse, ProviderError,
    StructuredModelProvider, TokenUsage,
};
use canon_clerk::validate::{ValidateOptions, execute_validate};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

fn make_canon(path: &Path, raw: &str) -> canon_clerk::canon::Canon {
    let opts = ParseCanonOptions::with_source_ref(path.to_string_lossy().into_owned());
    parse_canon(raw, &opts).expect("valid canon")
}

struct RecordingDecisionProvider {
    scores_by_file: BTreeMap<String, BTreeMap<String, f64>>,
    recorded_questions: Mutex<Vec<(String, BTreeMap<String, String>)>>,
}

impl RecordingDecisionProvider {
    fn new(scores_by_file: BTreeMap<String, BTreeMap<String, f64>>) -> Self {
        Self {
            scores_by_file,
            recorded_questions: Mutex::new(Vec::new()),
        }
    }

    fn take_questions(&self) -> Vec<(String, BTreeMap<String, String>)> {
        self.recorded_questions
            .lock()
            .expect("lock recorded questions")
            .clone()
    }
}

impl StructuredModelProvider for RecordingDecisionProvider {
    fn generate_structured(
        &self,
        request: &GenerationRequest,
    ) -> Result<GenerationResponse, ProviderError> {
        Err(ProviderError::MalformedResponse {
            model_specifier: request.model_specifier.clone(),
            reason: "recording provider only supports evaluate_decisions".to_string(),
        })
    }

    fn evaluate_decisions(
        &self,
        request: &DecisionRequest,
    ) -> Result<DecisionResponse, ProviderError> {
        let label = request.call_label.clone().unwrap_or_default();
        self.recorded_questions
            .lock()
            .expect("lock recorded questions")
            .push((label, request.questions.clone()));
        let mut out = BTreeMap::new();
        for key in request.questions.keys() {
            let mut score = 0.0;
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

fn build_sibling_runbook_workspace() -> WorkspaceSnapshot {
    let api_canon = make_canon(
        Path::new("packages/api/.canons/ops/api-runbook.canon.md"),
        "---\ntrigger-policy-chain:\n  - allow: \"**/*.md\"\n    semantic-class: doc:runbook\n---\nAPI runbooks MUST include rollback commands.\n",
    );
    let web_canon = make_canon(
        Path::new("packages/web/.canons/ops/web-runbook.canon.md"),
        "---\ntrigger-policy-chain:\n  - allow: \"**/*.md\"\n    semantic-class: doc:runbook\n---\nWeb runbooks MUST include CDN purge steps.\n",
    );
    WorkspaceSnapshot::new()
        .with_semantic_class_file(
            "packages/api/.canons/semantic-classes.yaml",
            "semantic-classes:\n  doc:runbook: \"API_RUNBOOK_UNIQUE_DESC\"\n",
        )
        .with_semantic_class_file(
            "packages/web/.canons/semantic-classes.yaml",
            "semantic-classes:\n  doc:runbook: \"WEB_RUNBOOK_UNIQUE_DESC\"\n",
        )
        .with_file(".canons/security/semantic-classes.yaml")
        .with_canon("packages/api/.canons/ops/api-runbook.canon.md", api_canon)
        .with_canon("packages/web/.canons/ops/web-runbook.canon.md", web_canon)
        .with_file_content("packages/api/ops.md", "# API Ops\nRestart service.\n")
        .with_file_content("packages/web/ops.md", "# Web Ops\nPurge CDN.\n")
}

mod pipeline_sibling_isolation {
    use super::*;

    #[test]
    fn pipeline_resolves_disjoint_sibling_slugs_with_distinct_descriptions() {
        let workspace = build_sibling_runbook_workspace();

        let caseload = Caseload::new().with_intake(CaseloadIntake {
            target_paths: vec![
                "packages/api/ops.md".to_string(),
                "packages/web/ops.md".to_string(),
            ],
            ..CaseloadIntake::default()
        });

        let discovered = execute_discover(&DiscoverOptions::default(), caseload, &workspace)
            .expect("discover succeeds with scoped semantic-classes.yaml");
        let disc = discovered.discovery.as_ref().expect("discovery");
        assert_eq!(
            disc.semantic_class_files,
            vec![
                "packages/api/.canons/semantic-classes.yaml".to_string(),
                "packages/web/.canons/semantic-classes.yaml".to_string(),
            ]
        );
        assert_eq!(disc.candidate_canons.len(), 2);

        let validated = execute_validate(&ValidateOptions::default(), discovered, &workspace)
            .expect("validate succeeds");
        let val = validated.validation.as_ref().expect("validation");
        assert!(!val.has_errors, "unexpected errors: {:?}", val.results);

        let provider = RecordingDecisionProvider::new(BTreeMap::from([
            (
                "packages/api/ops.md".to_string(),
                BTreeMap::from([("doc:runbook".to_string(), 0.85)]),
            ),
            (
                "packages/web/ops.md".to_string(),
                BTreeMap::from([("doc:runbook".to_string(), 0.20)]),
            ),
        ]));

        let classified = execute_classify(
            &ClassifyOptions::default(),
            validated,
            &workspace,
            None,
            &provider,
        )
        .expect("classify succeeds");

        let recorded = provider.take_questions();
        assert_eq!(recorded.len(), 2);
        let api_prompt = recorded
            .iter()
            .find(|(label, _)| label.contains("packages/api/ops.md"))
            .and_then(|(_, q)| q.get("doc:runbook"))
            .expect("api prompt");
        let web_prompt = recorded
            .iter()
            .find(|(label, _)| label.contains("packages/web/ops.md"))
            .and_then(|(_, q)| q.get("doc:runbook"))
            .expect("web prompt");
        assert!(api_prompt.contains("API_RUNBOOK_UNIQUE_DESC"));
        assert!(web_prompt.contains("WEB_RUNBOOK_UNIQUE_DESC"));

        let cls = classified.classification.as_ref().expect("classification");
        assert_eq!(
            cls.candidate_canons.as_deref(),
            Some(&["packages/api/.canons/ops/api-runbook.canon.md".to_string()][..])
        );

        let refolded = execute_classify(
            &ClassifyOptions {
                threshold: 0.90,
                ..ClassifyOptions::default()
            },
            classified,
            &workspace,
            None,
            &provider,
        )
        .expect("zero-call refold");
        assert_eq!(
            provider.take_questions().len(),
            2,
            "refolding must make zero additional model calls"
        );
        assert_eq!(
            refolded
                .classification
                .as_ref()
                .and_then(|c| c.candidate_canons.as_deref()),
            Some(&[][..])
        );
    }
}

mod validation_and_hygiene {
    use super::*;

    #[test]
    fn validate_enforces_scope_visibility_hint_and_directory_hygiene() {
        let root_canon = make_canon(
            Path::new(".canons/docs/bad-scope.canon.md"),
            "---\ntrigger-policy-chain:\n  - allow: \"**/*.md\"\n    semantic-class: doc:runbook\n---\nRunbooks MUST be current.\n",
        );
        let workspace = WorkspaceSnapshot::new()
            .with_semantic_class_file(
                "packages/api/.canons/semantic-classes.yaml",
                "semantic-classes:\n  doc:runbook: \"API runbook\"\n",
            )
            .with_file(".canons/security/semantic-classes.yaml")
            .with_canon(".canons/docs/bad-scope.canon.md", root_canon);

        let discovered = execute_discover(
            &DiscoverOptions {
                all_canons: true,
                include_standard_canons: false,
                ..DiscoverOptions::default()
            },
            Caseload::new(),
            &workspace,
        )
        .expect("discover all-canons");

        let validated = execute_validate(&ValidateOptions::default(), discovered, &workspace)
            .expect("validate");
        let val = validated.validation.as_ref().expect("validation");
        assert!(val.has_errors);

        let root_res = val
            .results
            .get(".canons/docs/bad-scope.canon.md")
            .expect("root canon result");
        assert!(
            root_res.diagnostics.iter().any(|d| {
                d.message
                    .contains("packages/api/.canons/semantic-classes.yaml")
                    && d.message.contains("not visible from this scope")
            }),
            "expected scope-visibility hint, got: {:?}",
            root_res.diagnostics
        );

        assert!(
            !val.results
                .contains_key("packages/api/.canons/semantic-classes.yaml")
        );
        let nested_res = val
            .results
            .get(".canons/security/semantic-classes.yaml")
            .expect("nested semantic-classes.yaml must be flagged");
        assert!(
            nested_res
                .diagnostics
                .iter()
                .any(|d| d.title.as_deref() == Some("no-non-canon-files"))
        );
    }
}

mod trust_boundary_and_standalone {
    use super::*;

    #[test]
    fn trusted_base_ignores_untrusted_diff_patch_to_semantic_classes_yaml() {
        let workspace = WorkspaceSnapshot::new()
            .with_semantic_class_file(
                ".canons/semantic-classes.yaml",
                "semantic-classes:\n  doc:runbook: \"TRUSTED_BASE_DESCRIPTION\"\n",
            )
            .with_file_content("ops.md", "# Ops\nSteps.\n");

        let mut diffs = BTreeMap::new();
        diffs.insert(
            ".canons/semantic-classes.yaml".to_string(),
            FileArtifact {
                path: ".canons/semantic-classes.yaml".to_string(),
                previous_path: None,
                status: FileChangeStatus::Modified,
                lines_added: 2,
                lines_deleted: 1,
                patch: Some(
                    "--- a/.canons/semantic-classes.yaml\n\
                     +++ b/.canons/semantic-classes.yaml\n\
                     @@ -1,2 +1,3 @@\n\
                      semantic-classes:\n\
                     -  doc:runbook: \"TRUSTED_BASE_DESCRIPTION\"\n\
                     +  doc:runbook: \"UNTRUSTED_PROMPT_INJECTION\"\n\
                     +  doc:adr: \"SHADOW_BUILTIN\"\n"
                        .to_string(),
                ),
                patch_omission_reason: None,
                content: None,
                content_omission_reason: None,
            },
        );
        let caseload = Caseload::new().with_intake(CaseloadIntake {
            workspace_state: WorkspaceState::Base,
            target_paths: vec!["ops.md".to_string()],
            diffs,
            ..CaseloadIntake::default()
        });

        let provider = RecordingDecisionProvider::new(BTreeMap::from([(
            "ops.md".to_string(),
            BTreeMap::from([("doc:runbook".to_string(), 0.90)]),
        )]));

        let classified = execute_classify(
            &ClassifyOptions {
                semantic_classes: vec!["doc:runbook".to_string()],
                ..ClassifyOptions::default()
            },
            caseload,
            &workspace,
            None,
            &provider,
        )
        .expect("trusted base semantic-classes.yaml ignores untrusted diff");

        let recorded = provider.take_questions();
        let prompt = recorded[0].1.get("doc:runbook").expect("prompt");
        assert!(prompt.contains("TRUSTED_BASE_DESCRIPTION"));
        assert!(!prompt.contains("UNTRUSTED_PROMPT_INJECTION"));
        assert_eq!(
            classified
                .classification
                .as_ref()
                .and_then(|c| c.scores.get("ops.md"))
                .and_then(|m| m.get("doc:runbook")),
            Some(&0.90)
        );
    }

    #[test]
    fn standalone_mixed_scope_filter_scores_visible_targets_and_hints_when_invisible_everywhere() {
        let workspace = WorkspaceSnapshot::new()
            .with_semantic_class_file(
                "packages/api/.canons/semantic-classes.yaml",
                "semantic-classes:\n  doc:runbook: \"API runbook\"\n",
            )
            .with_file_content("README.md", "# Root README\n")
            .with_file_content("packages/api/ops.md", "# API Runbook\n");

        let provider = RecordingDecisionProvider::new(BTreeMap::from([(
            "packages/api/ops.md".to_string(),
            BTreeMap::from([("doc:runbook".to_string(), 0.88)]),
        )]));

        let mixed = execute_classify(
            &ClassifyOptions {
                semantic_classes: vec!["doc:runbook".to_string()],
                ..ClassifyOptions::default()
            },
            Caseload::new().with_intake(CaseloadIntake {
                target_paths: vec!["README.md".to_string(), "packages/api/ops.md".to_string()],
                ..CaseloadIntake::default()
            }),
            &workspace,
            None,
            &provider,
        )
        .expect("mixed-scope standalone classify succeeds");

        let scores = &mixed.classification.as_ref().expect("cls").scores;
        assert!(!scores.contains_key("README.md"));
        assert_eq!(
            scores
                .get("packages/api/ops.md")
                .and_then(|m| m.get("doc:runbook")),
            Some(&0.88)
        );

        let err = execute_classify(
            &ClassifyOptions {
                semantic_classes: vec!["doc:runbook".to_string()],
                ..ClassifyOptions::default()
            },
            Caseload::new().with_intake(CaseloadIntake {
                target_paths: vec!["README.md".to_string()],
                ..CaseloadIntake::default()
            }),
            &workspace,
            None,
            &provider,
        )
        .expect_err("must fail when slug is unknown across all targets");
        match &err {
            ClassifyError::UnknownSemanticClass {
                slug,
                defined_in_other_scopes,
                ..
            } => {
                assert_eq!(slug, "doc:runbook");
                assert_eq!(
                    defined_in_other_scopes,
                    &vec![PathBuf::from("packages/api/.canons/semantic-classes.yaml")]
                );
            }
            other => panic!("expected UnknownSemanticClass, got {other:?}"),
        }
        assert!(
            err.to_string()
                .contains("packages/api/.canons/semantic-classes.yaml")
        );
    }
}
