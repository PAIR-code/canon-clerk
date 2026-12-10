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

//! Read-only Caseload reporting and pipeline visualization engine (`docs/architecture/report.md`).

mod html;
mod html_sections;
mod markdown;
mod model;
mod svg_charts;
mod svg_sankey;
mod telemetry_join;

pub use html::render_html;
pub use markdown::render_markdown;
pub use model::{
    CanonFate, CanonLifecycle, ExhibitEntry, FunnelCounts, ReportFormat, ReportModel,
    build_report_model,
};
pub use telemetry_join::{StageTiming, TelemetrySummary, parse_telemetry_jsonl};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caseload::{
        AnnotationLevel, CanonAdjudication, CanonDocketAssessment, CanonVettingAssessment,
        Caseload, CaseloadDiscovery, CaseloadDocket, CaseloadEvidence, CaseloadIntake,
        CaseloadVerdict, CaseloadVetting, CodeAnnotation, ColorabilityStatus, ExhibitAssessment,
        FileArtifact, FileChangeStatus, VerdictStatus, VettingStatus,
    };
    use crate::provider::TokenUsage;
    use crate::telemetry::{PipelineStage, TelemetryEvent};
    use std::collections::BTreeMap;

    fn sample_intake_and_discovery() -> (CaseloadIntake, CaseloadDiscovery) {
        let mut diffs = BTreeMap::new();
        diffs.insert(
            "src/app.rs".to_string(),
            FileArtifact {
                path: "src/app.rs".to_string(),
                previous_path: None,
                status: FileChangeStatus::Modified,
                lines_added: 3,
                lines_deleted: 0,
                patch: Some(
                    "@@ -1,2 +1,5 @@\n fn main() {}\n+// line 2\n+// bad <script>alert(1)</script>\n+// line 4\n"
                        .to_string(),
                ),
                content: None,
                patch_omission_reason: None,
                content_omission_reason: None,
            },
        );
        let intake = CaseloadIntake {
            pr_title: Some("feat: test <script>xss</script>".to_string()),
            diffs,
            ..CaseloadIntake::default()
        };
        let discovery = CaseloadDiscovery {
            target_files: vec!["src/app.rs".to_string()],
            candidate_canons: vec![
                "builtin:test/rule-a".to_string(),
                "builtin:test/rule-b".to_string(),
            ],
            ..CaseloadDiscovery::default()
        };
        (intake, discovery)
    }

    fn sample_caseload() -> Caseload {
        let (intake, discovery) = sample_intake_and_discovery();
        let mut docket_cases = BTreeMap::new();
        docket_cases.insert(
            "builtin:test/rule-a".to_string(),
            CanonDocketAssessment {
                colorability_summary: "docketed".to_string(),
                colorability_score: 0.91,
                colorability_status: ColorabilityStatus::Docketed,
            },
        );
        docket_cases.insert(
            "builtin:test/rule-b".to_string(),
            CanonDocketAssessment {
                colorability_summary: "dismissed".to_string(),
                colorability_score: 0.12,
                colorability_status: ColorabilityStatus::Dismissed,
            },
        );
        let mut exhibits = BTreeMap::new();
        exhibits.insert(
            "builtin:test/rule-a".to_string(),
            vec![ExhibitAssessment {
                file_path: "src/app.rs".to_string(),
                admissibility_summary: "admitted".to_string(),
                admissibility_score: 0.88,
                admissibility_status: crate::caseload::AdmissibilityStatus::Admitted,
            }],
        );
        let mut vet_cases = BTreeMap::new();
        vet_cases.insert(
            "builtin:test/rule-a".to_string(),
            CanonVettingAssessment {
                vetting_summary: "contested".to_string(),
                vetting_score: 0.25,
                exception_claim_score: Some(0.1),
                vetting_status: VettingStatus::Contested,
                contested_exhibits: vec!["src/app.rs".to_string()],
                contested_spans: Vec::new(),
            },
        );
        Caseload {
            version: "1.0".to_string(),
            intake: Some(intake),
            discovery: Some(discovery),
            validation: None,
            config: None,
            survey: None,
            probe: None,
            classification: None,
            apprisal: None,
            docket: Some(CaseloadDocket {
                cases: docket_cases,
                active_docket: vec!["builtin:test/rule-a".to_string()],
                anomalies: Vec::new(),
            }),
            evidence: Some(CaseloadEvidence {
                exhibits,
                active_cases: vec!["builtin:test/rule-a".to_string()],
                anomalies: Vec::new(),
            }),
            vetting: Some(CaseloadVetting {
                cases: vet_cases,
                vetted_cases: vec![],
                contested_cases: vec!["builtin:test/rule-a".to_string()],
            }),
            verdict: Some(CaseloadVerdict {
                status: VerdictStatus::Fail,
                summary: "1 of 1 adjudicated case(s) failed.".to_string(),
                adjudications: vec![CanonAdjudication {
                    canon_path: "builtin:test/rule-a".to_string(),
                    compliance_summary: "Violates `rule-a` with <b>raw</b>.".to_string(),
                    compliance_score: 0.1,
                    status: VerdictStatus::Fail,
                    annotations: vec![CodeAnnotation {
                        path: "src/app.rs".to_string(),
                        start_line: 3,
                        end_line: 3,
                        start_column: None,
                        end_column: None,
                        annotation_level: AnnotationLevel::Failure,
                        message: "Disallowed `line 3`.".to_string(),
                        title: None,
                    }],
                }],
            }),
        }
    }

    mod html_rendering {
        use super::*;

        #[test]
        fn test_html_report_escapes_untrusted_content_and_anchors_diff() {
            let caseload = sample_caseload();
            let events = vec![
                TelemetryEvent::StageStart {
                    stage: PipelineStage::Docket,
                    timestamp: "2026-12-10T00:00:00.000Z".to_string(),
                },
                TelemetryEvent::StageFinish {
                    stage: PipelineStage::Docket,
                    duration_ms: 420,
                    usage: Some(TokenUsage {
                        prompt_tokens: 1200,
                        completion_tokens: 0,
                        reasoning_tokens: 0,
                        total_tokens: 1200,
                    }),
                },
            ];
            let model = build_report_model(&caseload, Some(&events));
            assert_eq!(model.funnel.candidates, 2);
            assert_eq!(model.funnel.docketed, 1);
            assert_eq!(model.funnel.dismissed, 1);
            assert_eq!(model.funnel.audit_failed, 1);

            let html = render_html(&model);
            assert!(!html.contains("<script>xss</script>"));
            assert!(!html.contains("<script>alert(1)</script>"));
            assert!(html.contains("&lt;script&gt;xss&lt;/script&gt;"));
            assert!(html.contains("<code>rule-a</code>"));
            assert!(html.contains("&lt;b&gt;raw&lt;/b&gt;"));
            assert!(html.contains("Execution Waterfall"));
            assert!(html.contains("src/app.rs"));
        }
    }

    mod markdown_rendering {
        use super::*;

        #[test]
        fn test_markdown_report_contains_mermaid_and_diff_annotation() {
            let caseload = sample_caseload();
            let model = build_report_model(&caseload, None);
            let md = render_markdown(&model);
            assert!(md.contains("```mermaid\nflowchart LR"));
            assert!(md.contains("FAIL (0.10)"));
            assert!(md.contains("```diff"));
            assert!(md.contains("src/app.rs:L3"));
        }
    }

    mod partial_caseloads {
        use super::*;

        #[test]
        fn test_partial_caseload_renders_without_panic() {
            let caseload = Caseload::default();
            let model = build_report_model(&caseload, None);
            assert_eq!(model.verdict_status, None);
            let html = render_html(&model);
            assert!(html.contains("PARTIAL CASELOAD"));
            let md = render_markdown(&model);
            assert!(md.contains("Partial Caseload"));
        }
    }

    mod telemetry_parsing {
        use super::*;

        #[test]
        fn test_parse_telemetry_jsonl_roundtrip() {
            let line = r#"{"event":"StageFinish","stage":"docket","duration_ms":250}"#;
            let parsed = parse_telemetry_jsonl(line);
            assert!(parsed.is_ok());
            assert_eq!(parsed.map(|v| v.len()).unwrap_or(0), 1);
        }
    }
}
