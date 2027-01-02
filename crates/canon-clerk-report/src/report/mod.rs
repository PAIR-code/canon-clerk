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

mod csp;
mod html;
mod html_sections;
mod html_trials;
mod markdown;
mod markdown_links;
mod markdown_sections;
mod model;
mod model_thresholds;
mod project;
mod svg_charts;
mod svg_polarization_data;
mod svg_polarization_vet;
mod svg_sankey;
mod svg_sankey_data;
mod svg_telemetry_charts;
mod telemetry_join;

pub use html::render_html;
pub use markdown::{
    CheckRunMarkdown, MarkdownRenderOptions, MarkdownRepoContext, render_check_run_markdown,
    render_markdown, render_markdown_with_options,
};
pub use markdown_links::{DEFAULT_GITHUB_BASE_REF, DEFAULT_GITHUB_SERVER_URL};
pub use model::{
    CanonFate, CanonLifecycle, ExhibitEntry, FunnelCounts, ReportFormat, ReportModel,
    StageThresholds,
};
pub use project::build_report_model;
pub use telemetry_join::{StageTiming, TelemetrySummary, parse_telemetry_jsonl};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caseload::{
        AdmissibilityStatus, AnnotationLevel, CanonAdjudication, CanonDocketAssessment,
        CanonVettingAssessment, Caseload, CaseloadDiscovery, CaseloadDocket, CaseloadEvidence,
        CaseloadIntake, CaseloadVerdict, CaseloadVetting, CodeAnnotation, ColorabilityStatus,
        ExhibitAssessment, ExhibitVettingScores, FileArtifact, FileChangeStatus, VerdictStatus,
        VettingStatus,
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
                "standard:test/rule-a".to_string(),
                "standard:test/rule-b".to_string(),
            ],
            ..CaseloadDiscovery::default()
        };
        (intake, discovery)
    }

    fn sample_caseload() -> Caseload {
        let (intake, discovery) = sample_intake_and_discovery();
        let mut docket_cases = BTreeMap::new();
        docket_cases.insert(
            "standard:test/rule-a".to_string(),
            CanonDocketAssessment {
                colorability_summary: "docketed".to_string(),
                colorability_score: 0.91,
                colorability_status: ColorabilityStatus::Docketed,
            },
        );
        docket_cases.insert(
            "standard:test/rule-b".to_string(),
            CanonDocketAssessment {
                colorability_summary: "dismissed".to_string(),
                colorability_score: 0.12,
                colorability_status: ColorabilityStatus::Dismissed,
            },
        );
        let exhibits = BTreeMap::from([(
            "standard:test/rule-a".to_string(),
            vec![ExhibitAssessment {
                file_path: "src/app.rs".to_string(),
                admissibility_summary: "admitted".to_string(),
                admissibility_score: 0.88,
                admissibility_status: crate::caseload::AdmissibilityStatus::Admitted,
                chunks: Vec::new(),
            }],
        )]);
        let vet_cases = BTreeMap::from([(
            "standard:test/rule-a".to_string(),
            CanonVettingAssessment {
                vetting_summary: "contested".to_string(),
                vetting_score: 0.25,
                evidence_sufficient_score: None,
                revet_outcome: None,
                vetting_status: VettingStatus::Contested,
                exhibit_scores: BTreeMap::new(),
                contested_exhibits: vec!["src/app.rs".to_string()],
                contested_spans: Vec::new(),
            },
        )]);
        Caseload {
            intake: Some(intake),
            discovery: Some(discovery),
            docket: Some(CaseloadDocket {
                cases: docket_cases,
                active_docket: vec!["standard:test/rule-a".to_string()],
                threshold: None,
            }),
            evidence: Some(CaseloadEvidence {
                exhibits,
                active_cases: vec!["standard:test/rule-a".to_string()],
                threshold: None,
            }),
            dismissal: None,
            vetting: Some(CaseloadVetting {
                cases: vet_cases,
                vetted_cases: vec![],
                contested_cases: vec!["standard:test/rule-a".to_string()],
                threshold: None,
                evidence_sufficient_threshold: None,
            }),
            verdict: Some(CaseloadVerdict {
                status: VerdictStatus::Fail,
                summary: "1 of 1 adjudicated case(s) failed.".to_string(),
                threshold: None,
                adjudications: vec![CanonAdjudication {
                    canon_path: "standard:test/rule-a".to_string(),
                    compliance_summary: "Violates `rule-a` with <b>raw</b>.".to_string(),
                    compliance_score: 0.1,
                    status: VerdictStatus::Fail,
                    remediation: Some(
                        "Replace `line 3` with a compliant call and escape <i>tags</i>."
                            .to_string(),
                    ),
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
            ..Caseload::new()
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
            assert!(html.contains("remediation-card"));
            assert!(html.contains("<code>line 3</code>"));
            assert!(html.contains("&lt;i&gt;tags&lt;/i&gt;"));
            assert!(html.contains("Execution Waterfall"));
            assert!(html.contains("src/app.rs"));
        }

        #[test]
        fn test_html_report_toggles_telemetry_token_and_tpm_charts() {
            let caseload = sample_caseload();
            let events = vec![TelemetryEvent::StageFinish {
                stage: PipelineStage::Docket,
                duration_ms: 420,
                usage: Some(TokenUsage {
                    prompt_tokens: 1200,
                    completion_tokens: 0,
                    reasoning_tokens: 0,
                    total_tokens: 1200,
                }),
            }];
            let with_tel = render_html(&build_report_model(&caseload, Some(&events)));
            assert!(with_tel.contains("Token Volume by Stage</h2>"));
            assert!(with_tel.contains("Effective Burst Rate (TPM) by Stage</h2>"));

            let without_tel = render_html(&build_report_model(&caseload, None));
            assert!(!without_tel.contains("Token Volume by Stage"));
            assert!(!without_tel.contains("Effective Burst Rate (TPM) by Stage"));
        }

        #[test]
        fn test_html_report_emits_strict_csp_matching_inline_script_hash() {
            use base64::Engine as _;

            let caseload = sample_caseload();
            let model = build_report_model(&caseload, None);
            let html = render_html(&model);

            let script_start =
                html.find("<script>").expect("inline script start") + "<script>".len();
            let script_end = html[script_start..]
                .find("</script>")
                .expect("inline script end")
                + script_start;
            let script_body = &html[script_start..script_end];
            let digest = ring::digest::digest(&ring::digest::SHA256, script_body.as_bytes());
            let expected_hash = base64::engine::general_purpose::STANDARD.encode(digest.as_ref());
            let expected_meta = format!(
                "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; script-src 'sha256-{expected_hash}'; base-uri 'none'; form-action 'none'\" />"
            );
            assert!(
                html.contains(&expected_meta),
                "expected CSP meta tag matching embedded script bytes"
            );
        }

        #[test]
        fn test_html_report_omits_kpi_chips_and_surfaces_failing_canon_jump_links() {
            let mut caseload = sample_caseload();
            if let Some(disc) = caseload.discovery.as_mut() {
                disc.corpus_count = Some(50);
            }
            let events = vec![TelemetryEvent::StageFinish {
                stage: PipelineStage::Docket,
                duration_ms: 420,
                usage: Some(TokenUsage {
                    prompt_tokens: 1200,
                    completion_tokens: 80,
                    reasoning_tokens: 0,
                    total_tokens: 1280,
                }),
            }];
            let model = build_report_model(&caseload, Some(&events));
            let html = render_html(&model);

            assert!(!html.contains("class=\"kpi-grid\""));
            assert!(!html.contains("class=\"hdr-stats"));
            assert!(!html.contains("class=\"stat-box\""));
            assert!(!html.contains("Sieve Pruned"));
            assert!(!html.contains("Wall-Clock"));
            assert!(!html.contains("Output Tokens"));

            let hdr_end = html.find("</header>").expect("header end");
            let callout_pos = html
                .find("<section class=\"fail-callout\"")
                .expect("failing canons callout");
            let sankey_pos = html
                .find("1. The Caseload Sieve")
                .expect("caseload sieve heading");
            assert!(hdr_end < callout_pos && callout_pos < sankey_pos);

            let failing = model
                .canons
                .iter()
                .find(|c| c.fate == CanonFate::Fail)
                .expect("failing canon");
            let expected_href = format!("href=\"#trial-{}\"", failing.anchor_id);
            let expected_data = format!("data-trial=\"{}\"", failing.anchor_id);
            let expected_trial_id = format!("<details id=\"trial-{}\"", failing.anchor_id);
            assert!(html.contains(&expected_href));
            assert!(html.contains(&expected_data));
            assert!(html.contains(&expected_trial_id));
            assert!(html.contains("FAILING CANONS (1)"));
            assert!(html.contains(&format!(">{}</a", failing.short_name)));
        }

        #[test]
        fn test_html_report_omits_failing_callout_on_pass_and_partial_caseloads() {
            let mut pass_caseload = sample_caseload();
            if let Some(verdict) = pass_caseload.verdict.as_mut() {
                for adj in &mut verdict.adjudications {
                    adj.status = VerdictStatus::Pass;
                    adj.compliance_score = 0.95;
                }
                verdict.status = VerdictStatus::Pass;
            }
            let pass_html = render_html(&build_report_model(&pass_caseload, None));
            assert!(!pass_html.contains("class=\"fail-callout\""));
            assert!(!pass_html.contains("FAILING CANONS"));

            let mut partial = sample_caseload();
            partial.verdict = None;
            let partial_html = render_html(&build_report_model(&partial, None));
            assert!(!partial_html.contains("class=\"fail-callout\""));
            assert!(!partial_html.contains("Sieve Pruned"));
        }
    }

    mod markdown_rendering {
        use super::*;

        #[test]
        fn test_markdown_report_orders_failing_trials_above_mermaid_and_omits_kpi_table() {
            let caseload = sample_caseload();
            let model = build_report_model(&caseload, None);
            let md = render_markdown(&model);
            assert!(md.contains("```mermaid\nflowchart LR"));
            assert!(md.contains("FAIL (0.10)"));
            assert!(md.contains("**Remediation:** Replace `line 3` with a compliant call"));
            assert!(md.contains("```diff"));
            assert!(md.contains("src/app.rs:L3"));
            assert!(!md.contains("| `discover` | `docket` |"));

            let header_pos = md
                .find("# Canon Clerk Report — FAIL")
                .expect("header present");
            let trials_pos = md
                .find("## Forensic Trial Records (1)")
                .expect("trials present");
            let docket_pos = md
                .find("## Active Docket Summary (1)")
                .expect("docket present");
            let sieve_pos = md.find("## The Caseload Sieve").expect("sieve present");
            assert!(header_pos < trials_pos);
            assert!(trials_pos < docket_pos);
            assert!(docket_pos < sieve_pos);
        }

        #[test]
        fn test_check_run_markdown_splits_summary_callout_and_action_first_text() {
            let caseload = sample_caseload();
            let model = build_report_model(&caseload, None);
            let md = render_check_run_markdown(
                &model,
                &MarkdownRenderOptions {
                    report_url: Some("https://example.github.io/canon-clerk/pr-502/report.html"),
                    repo_context: None,
                    max_chars: Some(65_535),
                },
            );
            assert!(
                md.summary.contains(
                    "[View interactive HTML report →](<https://example.github.io/canon-clerk/pr-502/report.html>)"
                )
            );
            assert!(md.summary.contains("> [!CAUTION]"));
            assert!(md.summary.contains(
                "[`standard:test/rule-a`](https://github.com/PAIR-code/canon-clerk/blob/main/canons/standard/test/rule-a.canon.md) (`0.10`, 1 annotation)"
            ));
            assert!(!md.summary.contains("```mermaid\nflowchart LR"));
            assert!(!md.summary.contains("## Forensic Trial Records"));

            let text = md.text.expect("detail text present");
            let trials_pos = text
                .find("## Forensic Trial Records (1)")
                .expect("trials present");
            let docket_pos = text
                .find("## Active Docket Summary (1)")
                .expect("docket present");
            let sieve_pos = text.find("## The Caseload Sieve").expect("sieve present");
            assert!(trials_pos < docket_pos);
            assert!(docket_pos < sieve_pos);
            assert!(text.contains("<details open>"));
            assert!(text.contains("**Remediation:** Replace `line 3` with a compliant call"));
            assert_eq!(
                text.matches("<details").count(),
                text.matches("</details>").count()
            );

            // PASS runs omit the CAUTION callout from output.summary.
            let mut pass_caseload = sample_caseload();
            pass_caseload.verdict = Some(CaseloadVerdict::from_adjudications(vec![
                CanonAdjudication {
                    canon_path: "standard:test/rule-a".to_string(),
                    compliance_summary: "Compliant.".to_string(),
                    compliance_score: 0.95,
                    status: VerdictStatus::Pass,
                    remediation: None,
                    annotations: Vec::new(),
                },
            ]));
            let pass_md = render_check_run_markdown(
                &build_report_model(&pass_caseload, None),
                &MarkdownRenderOptions::default(),
            );
            assert!(!pass_md.summary.contains("> [!CAUTION]"));
        }

        fn outlink_sample_model() -> ReportModel {
            let mut caseload = sample_caseload();
            caseload.vetting = None;
            caseload.discovery = Some(CaseloadDiscovery {
                candidate_canons: vec![
                    "standard:testing/no-flaky-sleeps".to_string(),
                    "extended:agent-scripts/require-help.canon.md".to_string(),
                    ".canons/repo/custom-rule.canon.md".to_string(),
                    "../escape/unsafe.canon.md".to_string(),
                ],
                ..CaseloadDiscovery::default()
            });
            let ann = |path: &str, start_line, end_line, msg: &str| CodeAnnotation {
                path: path.to_string(),
                start_line,
                end_line,
                start_column: None,
                end_column: None,
                annotation_level: AnnotationLevel::Failure,
                message: msg.to_string(),
                title: None,
            };
            let fail = |canon: &str, score, anns| CanonAdjudication {
                canon_path: canon.to_string(),
                compliance_summary: format!("Violation in {canon}."),
                compliance_score: score,
                status: VerdictStatus::Fail,
                remediation: None,
                annotations: anns,
            };
            caseload.verdict = Some(CaseloadVerdict::from_adjudications(vec![
                fail(
                    "standard:testing/no-flaky-sleeps",
                    0.10,
                    vec![ann("src/app.rs", 3, 3, "Single-line finding")],
                ),
                fail(
                    "extended:agent-scripts/require-help.canon.md",
                    0.15,
                    vec![ann("scripts/my tool.sh", 10, 15, "Multi-line finding")],
                ),
                fail(".canons/repo/custom-rule.canon.md", 0.20, Vec::new()),
                fail("../escape/unsafe.canon.md", 0.25, Vec::new()),
            ]));
            build_report_model(&caseload, None)
        }

        #[test]
        fn test_markdown_outlinks_builtin_and_local_canons_and_deep_links_annotations() {
            let model = outlink_sample_model();

            // With repo context + head_sha: built-in, local, and line deep links all resolve.
            let ghes_ctx = MarkdownRepoContext {
                server_url: reqwest::Url::parse("https://github.enterprise.local/")
                    .expect("valid url"),
                repository: "acme/widget".to_string(),
                base_ref: "develop".to_string(),
                head_sha: Some("abc123def".to_string()),
            };
            let linked = render_markdown_with_options(
                &model,
                &MarkdownRenderOptions {
                    report_url: None,
                    repo_context: Some(&ghes_ctx),
                    max_chars: None,
                },
            );
            assert!(linked.contains(
                "<summary><strong>FAIL (0.10)</strong> — <code>standard:testing/no-flaky-sleeps</code></summary>"
            ));
            assert!(linked.contains(
                "**Canon:** [`standard:testing/no-flaky-sleeps`](https://github.com/PAIR-code/canon-clerk/blob/main/canons/standard/testing/no-flaky-sleeps.canon.md)"
            ));
            assert!(linked.contains(
                "**Canon:** [`extended:agent-scripts/require-help.canon.md`](https://github.com/PAIR-code/canon-clerk/blob/main/canons/extended/agent-scripts/require-help.canon.md)"
            ));
            assert!(linked.contains(
                "**Canon:** [`.canons/repo/custom-rule.canon.md`](https://github.enterprise.local/acme/widget/blob/develop/.canons/repo/custom-rule.canon.md)"
            ));
            assert!(!linked.contains("](../escape/unsafe.canon.md"));
            assert!(linked.contains(
                "**[`src/app.rs:L3`](https://github.enterprise.local/acme/widget/blob/abc123def/src/app.rs#L3)**"
            ));
            assert!(linked.contains(
                "**[`scripts/my tool.sh:L10-L15`](https://github.enterprise.local/acme/widget/blob/abc123def/scripts/my%20tool.sh#L10-L15)**"
            ));

            // Offline (no repo_context): built-in canons still link; local canons and annotations fall back cleanly.
            let offline = render_markdown(&model);
            assert!(offline.contains(
                "**Canon:** [`standard:testing/no-flaky-sleeps`](https://github.com/PAIR-code/canon-clerk/blob/main/canons/standard/testing/no-flaky-sleeps.canon.md)"
            ));
            assert!(!offline.contains("**Canon:** [`.canons/repo/custom-rule.canon.md`]"));
            assert!(offline.contains("**`src/app.rs:L3`** (`failure`)"));
            assert!(offline.contains("**`scripts/my tool.sh:L10-L15`** (`failure`)"));

            // Empty head_sha: local canon still links, but annotations fall back to plain code spans.
            let empty_sha_ctx = MarkdownRepoContext {
                server_url: reqwest::Url::parse(DEFAULT_GITHUB_SERVER_URL).expect("valid url"),
                repository: "acme/widget".to_string(),
                base_ref: String::new(),
                head_sha: Some("   ".to_string()),
            };
            let empty_sha = render_markdown_with_options(
                &model,
                &MarkdownRenderOptions {
                    report_url: None,
                    repo_context: Some(&empty_sha_ctx),
                    max_chars: None,
                },
            );
            assert!(empty_sha.contains(
                "**Canon:** [`.canons/repo/custom-rule.canon.md`](https://github.com/acme/widget/blob/main/.canons/repo/custom-rule.canon.md)"
            ));
            assert!(empty_sha.contains("**`src/app.rs:L3`** (`failure`)"));
        }

        #[test]
        fn test_progressive_truncation_preserves_failing_trials_and_never_breaks_tags() {
            let mut caseload = sample_caseload();
            caseload.vetting = None;
            let mut adjudications = vec![CanonAdjudication {
                canon_path: "standard:test/rule-fail".to_string(),
                compliance_summary: "Critical violation that must remain visible.".to_string(),
                compliance_score: 0.05,
                status: VerdictStatus::Fail,
                remediation: None,
                annotations: Vec::new(),
            }];
            for i in 0..20 {
                adjudications.push(CanonAdjudication {
                    canon_path: format!("standard:test/rule-pass-{i:02}"),
                    compliance_summary: "P".repeat(250),
                    compliance_score: 0.99,
                    status: VerdictStatus::Pass,
                    remediation: None,
                    annotations: Vec::new(),
                });
            }
            caseload.verdict = Some(CaseloadVerdict::from_adjudications(adjudications));
            let model = build_report_model(&caseload, None);

            // Tight budget: enough for header + failing trial, not enough for all 20 passing trials + docket + charts.
            let budget = 1_600;
            let combined = render_markdown_with_options(
                &model,
                &MarkdownRenderOptions {
                    report_url: Some("https://example.com/report.html"),
                    repo_context: None,
                    max_chars: Some(budget),
                },
            );
            assert!(combined.chars().count() <= budget);
            assert!(
                combined.contains(
                    "[View interactive HTML report →](<https://example.com/report.html>)"
                )
            );
            assert!(combined.contains("standard:test/rule-fail"));
            assert!(combined.contains("omitted to fit GitHub's 65,535-character limit"));
            // Charts drop first when trials/docket are omitted under budget pressure.
            assert!(!combined.contains("```mermaid\nflowchart LR"));
            // Mermaid fences and <details> tags remain strictly balanced.
            assert_eq!(combined.matches("```").count() % 2, 0);
            assert_eq!(
                combined.matches("<details").count(),
                combined.matches("</details>").count()
            );
        }

        #[test]
        fn test_progressive_truncation_compacts_giant_failing_trial_with_valid_closure() {
            let mut caseload = sample_caseload();
            caseload.vetting = None;
            caseload.verdict = Some(CaseloadVerdict::from_adjudications(vec![
                CanonAdjudication {
                    canon_path: "standard:test/giant-fail".to_string(),
                    compliance_summary: "X".repeat(4_000),
                    compliance_score: 0.01,
                    status: VerdictStatus::Fail,
                    remediation: None,
                    annotations: Vec::new(),
                },
            ]));
            let model = build_report_model(&caseload, None);

            let md = render_check_run_markdown(
                &model,
                &MarkdownRenderOptions {
                    report_url: None,
                    repo_context: None,
                    max_chars: Some(600),
                },
            );
            let text = md.text.expect("compact failing trial rendered");
            assert!(text.chars().count() <= 600);
            assert!(text.contains("standard:test/giant-fail"));
            assert!(text.contains("*(truncated)*"));
            assert_eq!(
                text.matches("<details").count(),
                text.matches("</details>").count()
            );
            assert_eq!(text.matches("```").count() % 2, 0);
        }

        #[test]
        fn test_markdown_report_emits_telemetry_xychart_blocks_when_present() {
            let caseload = sample_caseload();
            let events = vec![
                TelemetryEvent::StageFinish {
                    stage: PipelineStage::Discover,
                    duration_ms: 120,
                    usage: None,
                },
                TelemetryEvent::StageFinish {
                    stage: PipelineStage::Docket,
                    duration_ms: 600,
                    usage: Some(TokenUsage {
                        prompt_tokens: 1_200,
                        completion_tokens: 0,
                        reasoning_tokens: 0,
                        total_tokens: 1_200,
                    }),
                },
                TelemetryEvent::StageFinish {
                    stage: PipelineStage::Audit,
                    duration_ms: 3_000,
                    usage: Some(TokenUsage {
                        prompt_tokens: 2_000,
                        completion_tokens: 400,
                        reasoning_tokens: 100,
                        total_tokens: 2_500,
                    }),
                },
                TelemetryEvent::PipelineFinish {
                    total_duration_ms: 3_720,
                    total_tokens: 3_700,
                },
            ];
            let model = build_report_model(&caseload, Some(&events));
            let md = render_markdown(&model);

            assert!(md.contains(
                "**Telemetry:** `3.72s` wall-clock · `3700` total tokens (`400` output tokens)"
            ));
            assert!(md.contains("## Stage Latency\n\n```mermaid\nxychart-beta horizontal"));
            assert!(md.contains("x-axis [discover, docket, audit]"));
            assert!(md.contains("bar [120, 600, 3000]"));

            assert!(md.contains("## Token Volume by Stage\n\n```mermaid\nxychart-beta horizontal"));
            assert!(md.contains("title \"Total Tokens by Stage\""));
            assert!(md.contains("x-axis [docket, audit]"));
            assert!(md.contains("bar [1200, 2500]"));

            assert!(
                md.contains("## Effective Burst Rate (TPM)\n\n```mermaid\nxychart-beta horizontal")
            );
            assert!(md.contains("title \"Effective Burst Rate by Stage (TPM)\""));
            assert!(md.contains("bar [120000, 50000]"));
            assert_eq!(md.matches("```").count() % 2, 0);
        }

        #[test]
        fn test_markdown_telemetry_charts_guard_zero_duration_and_zero_tokens() {
            let caseload = sample_caseload();

            // Zero-duration stage with tokens: Token Volume renders, Latency & Burst TPM omit cleanly.
            let zero_dur_events = vec![TelemetryEvent::StageFinish {
                stage: PipelineStage::Docket,
                duration_ms: 0,
                usage: Some(TokenUsage {
                    prompt_tokens: 500,
                    completion_tokens: 0,
                    reasoning_tokens: 0,
                    total_tokens: 500,
                }),
            }];
            let md_zero_dur =
                render_markdown(&build_report_model(&caseload, Some(&zero_dur_events)));
            assert!(md_zero_dur.contains("## Token Volume by Stage"));
            assert!(!md_zero_dur.contains("## Stage Latency"));
            assert!(!md_zero_dur.contains("## Effective Burst Rate (TPM)"));
            assert_eq!(md_zero_dur.matches("```").count() % 2, 0);

            // Zero-token stages only: Latency renders, Token Volume & Burst TPM omit cleanly.
            let zero_tok_events = vec![TelemetryEvent::StageFinish {
                stage: PipelineStage::Discover,
                duration_ms: 250,
                usage: None,
            }];
            let md_zero_tok =
                render_markdown(&build_report_model(&caseload, Some(&zero_tok_events)));
            assert!(md_zero_tok.contains("## Stage Latency"));
            assert!(!md_zero_tok.contains("## Token Volume by Stage"));
            assert!(!md_zero_tok.contains("## Effective Burst Rate (TPM)"));
            assert_eq!(md_zero_tok.matches("```").count() % 2, 0);
        }

        #[test]
        fn test_check_run_truncation_drops_telemetry_charts_progressively_without_breaking_fences()
        {
            let caseload = sample_caseload();
            let events = vec![
                TelemetryEvent::StageFinish {
                    stage: PipelineStage::Docket,
                    duration_ms: 600,
                    usage: Some(TokenUsage {
                        prompt_tokens: 1_200,
                        completion_tokens: 0,
                        reasoning_tokens: 0,
                        total_tokens: 1_200,
                    }),
                },
                TelemetryEvent::StageFinish {
                    stage: PipelineStage::Audit,
                    duration_ms: 3_000,
                    usage: Some(TokenUsage {
                        prompt_tokens: 2_000,
                        completion_tokens: 400,
                        reasoning_tokens: 100,
                        total_tokens: 2_500,
                    }),
                },
            ];
            let model = build_report_model(&caseload, Some(&events));

            // Budget large enough for failing trial + docket + sieve, but not all telemetry charts.
            let limit = 1_350;
            let md = render_check_run_markdown(
                &model,
                &MarkdownRenderOptions {
                    report_url: None,
                    repo_context: None,
                    max_chars: Some(limit),
                },
            );
            let text = md.text.expect("detail text present");
            assert!(text.chars().count() <= limit);
            assert!(text.contains("## Forensic Trial Records (1)"));
            assert!(text.contains("```mermaid\nflowchart LR"));
            assert!(!text.contains("## Effective Burst Rate (TPM)"));
            assert_eq!(text.matches("```").count() % 2, 0);
            assert_eq!(
                text.matches("<details").count(),
                text.matches("</details>").count()
            );
        }
    }

    mod partial_caseloads {
        use super::*;

        #[test]
        fn test_partial_caseload_renders_without_panic() {
            let caseload = Caseload::default();
            let model = build_report_model(&caseload, None);
            assert_eq!(model.verdict_status, None);
            assert_eq!(model.thresholds, StageThresholds::default());
            let html = render_html(&model);
            assert!(html.contains("PARTIAL CASELOAD"));
            let md = render_markdown(&model);
            assert!(md.contains("Partial Caseload"));
        }

        #[test]
        fn test_report_model_projects_persisted_stage_thresholds_and_falls_back_for_legacy() {
            let mut caseload = sample_caseload();
            let legacy_model = build_report_model(&caseload, None);
            assert_eq!(legacy_model.thresholds, StageThresholds::default());

            caseload.docket = caseload.docket.map(|d| d.with_threshold(0.40));
            caseload.evidence = caseload.evidence.map(|e| e.with_threshold(0.65));
            caseload.dismissal = Some(
                crate::caseload::CaseloadDismissal::default()
                    .with_exception_claim_threshold(0.35)
                    .with_construct_present_threshold(0.18)
                    .with_exception_satisfied_threshold(0.88),
            );
            caseload.vetting = caseload.vetting.map(|v| v.with_threshold(0.72));
            caseload.verdict = caseload.verdict.map(|v| v.with_threshold(0.60));

            let custom_model = build_report_model(&caseload, None);
            assert_eq!(
                custom_model.thresholds,
                StageThresholds {
                    classify: 0.50,
                    docket: 0.40,
                    admit: 0.65,
                    vet: 0.72,
                    vet_exception: 0.35,
                    vet_construct_present: 0.18,
                    vet_exception_satisfied: 0.88,
                    vet_diff_triggered: 0.20,
                    vet_evidence_sufficient: 0.50,
                    trial_clear: 0.80,
                    trial_fail: 0.80,
                    audit: 0.60,
                }
            );
        }

        #[test]
        fn test_html_report_surfaces_construct_present_and_exc_sat_provenance() {
            use crate::caseload::{
                CanonDismissalAssessment, CaseDismissalDisposition, CaseloadDismissal,
                DismissalReason,
            };

            let mut caseload = sample_caseload();
            let mut dismissal_cases = BTreeMap::new();
            dismissal_cases.insert(
                "standard:test/rule-b".to_string(),
                CanonDismissalAssessment {
                    dismissal_summary: "Dismissed via construct absence.".to_string(),
                    disposition: CaseDismissalDisposition::Dismissed,
                    dismissal_reason: Some(DismissalReason::ConstructAbsent),
                    matched_exception_clause: None,
                    construct_present_score: Some(0.08),
                    diff_triggered_score: None,
                    exception_claim_score: Some(0.04),
                    exception_satisfied_score: None,
                    exception_clauses: Vec::new(),
                    exhibits: BTreeMap::new(),
                    dismissed_exhibits: Vec::new(),
                    retained_exhibits: Vec::new(),
                    escalated_exhibits: Vec::new(),
                },
            );
            dismissal_cases.insert(
                "standard:test/rule-a".to_string(),
                CanonDismissalAssessment {
                    dismissal_summary: "Dismissed via sanctioned exception.".to_string(),
                    disposition: CaseDismissalDisposition::Dismissed,
                    dismissal_reason: Some(DismissalReason::SanctionedException),
                    matched_exception_clause: Some(1),
                    construct_present_score: Some(0.92),
                    diff_triggered_score: None,
                    exception_claim_score: Some(0.85),
                    exception_satisfied_score: Some(0.96),
                    exception_clauses: Vec::new(),
                    exhibits: BTreeMap::new(),
                    dismissed_exhibits: Vec::new(),
                    retained_exhibits: Vec::new(),
                    escalated_exhibits: Vec::new(),
                },
            );
            caseload.dismissal = Some(CaseloadDismissal::from_cases(dismissal_cases));
            if let Some(vetting) = caseload.vetting.as_mut() {
                vetting.cases.insert(
                    "standard:test/rule-b".to_string(),
                    CanonVettingAssessment {
                        vetting_summary: "Cleared via construct absence.".to_string(),
                        vetting_score: 0.103,
                        evidence_sufficient_score: None,
                        revet_outcome: None,
                        vetting_status: VettingStatus::Vetted,
                        exhibit_scores: BTreeMap::new(),
                        contested_exhibits: Vec::new(),
                        contested_spans: Vec::new(),
                    },
                );
                if let Some(case) = vetting.cases.get_mut("standard:test/rule-a") {
                    case.vetting_score = 0.25;
                    case.vetting_status = VettingStatus::Vetted;
                }
            }
            if let Some(verdict) = caseload.verdict.as_mut() {
                verdict.adjudications.clear();
            }

            let model = build_report_model(&caseload, None);
            let rule_b = model
                .canons
                .iter()
                .find(|c| c.canon_path == "standard:test/rule-b")
                .expect("rule-b");
            assert_eq!(rule_b.vet_construct_present_score, Some(0.08));
            assert_eq!(rule_b.vet_exception_satisfied_score, None);

            let rule_a = model
                .canons
                .iter()
                .find(|c| c.canon_path == "standard:test/rule-a")
                .expect("rule-a");
            assert_eq!(rule_a.vet_construct_present_score, Some(0.92));
            assert_eq!(rule_a.vet_exception_satisfied_score, Some(0.96));

            let html = render_html(&model);
            assert!(html.contains(">present</text>"));
            assert!(html.contains(">exc sat</text>"));
            assert!(html.contains("vetted · absent"));
            assert!(html.contains("vetted · exc sat"));
            assert!(html.contains("pres 0.08"));
            assert!(html.contains("pres 0.92 · sat 0.96"));
        }

        #[test]
        fn test_html_report_renders_exception_legend_and_dual_vet_rows() {
            use crate::caseload::{
                CanonDismissalAssessment, CaseDismissalDisposition, CaseloadDismissal,
            };
            let mut caseload = sample_caseload();
            caseload.dismissal = Some(CaseloadDismissal::from_cases(BTreeMap::from([(
                "standard:test/rule-a".to_string(),
                CanonDismissalAssessment {
                    dismissal_summary: "Escalated.".to_string(),
                    disposition: CaseDismissalDisposition::Escalated,
                    dismissal_reason: None,
                    matched_exception_clause: None,
                    construct_present_score: Some(0.90),
                    diff_triggered_score: None,
                    exception_claim_score: Some(0.88),
                    exception_satisfied_score: None,
                    exception_clauses: Vec::new(),
                    exhibits: BTreeMap::new(),
                    dismissed_exhibits: Vec::new(),
                    retained_exhibits: Vec::new(),
                    escalated_exhibits: Vec::new(),
                },
            )])));
            if let Some(vetting) = caseload.vetting.as_mut()
                && let Some(case) = vetting.cases.get_mut("standard:test/rule-a")
            {
                case.vetting_score = 0.92;
                case.vetting_status = VettingStatus::Contested;
            }
            let exc_html = render_html(&build_report_model(&caseload, None));
            assert!(exc_html.contains("></span>Exception</span>"));
            assert!(exc_html.contains("<h2>4. Vet Scores</h2>"));
            assert!(exc_html.contains(">exception</text>"));
            assert!(exc_html.contains(">compliant</text>"));
        }

        #[test]
        fn test_html_sankey_legend_matches_encountered_flow_order() {
            let html = render_html(&build_report_model(&sample_caseload(), None));
            let card_start = html
                .find("<h2>1. The Caseload Sieve")
                .expect("sankey card heading");
            let legend_start = html[card_start..]
                .find("<div class=\"legend\">")
                .expect("sankey legend start")
                + card_start;
            let legend_end = html[legend_start..]
                .find("</div>")
                .expect("sankey legend end")
                + legend_start;
            let legend = &html[legend_start..legend_end];
            let labels = ["Active", "Dismissed", "Exception", "Fail", "Pass"];
            let positions: Vec<usize> = labels
                .iter()
                .map(|label| {
                    legend
                        .find(&format!("</span>{label}</span>"))
                        .unwrap_or_else(|| panic!("missing legend item {label}"))
                })
                .collect();
            assert!(
                positions.windows(2).all(|w| w[0] < w[1]),
                "expected legend order {labels:?}, got positions {positions:?} in {legend}"
            );
        }

        #[test]
        fn test_report_falls_back_cleanly_when_corpus_count_absent() {
            let caseload = sample_caseload();
            let model = build_report_model(&caseload, None);
            assert_eq!(model.funnel.corpus_count, None);
            assert_eq!(model.funnel.untriggered, None);
            let md = render_markdown(&model);
            assert!(!md.contains("corpus<br/>"));
            assert!(!md.contains("Un-triggered"));
            let html = render_html(&model);
            assert!(html.contains("viewBox=\"0 0 794 "));
            assert!(!html.contains("un-triggered"));
        }

        #[test]
        fn test_report_renders_corpus_stage_when_present() {
            let mut caseload = sample_caseload();
            if let Some(disc) = caseload.discovery.as_mut() {
                disc.corpus_count = Some(172);
            }
            let model = build_report_model(&caseload, None);
            assert_eq!(model.funnel.corpus_count, Some(172));
            assert_eq!(model.funnel.untriggered, Some(170));
            let md = render_markdown(&model);
            assert!(md.contains("C[\"corpus<br/>172 canons\"]"));
            assert!(md.contains("C -->|2| D[\"discover<br/>2 candidates\"]"));
            assert!(md.contains("C -.->|170| UT[\"Un-triggered<br/>0 tokens\"]"));
            let html = render_html(&model);
            assert!(html.contains("viewBox=\"0 0 926 "));
            assert!(html.contains("Canon corpus flowing through"));
            assert!(html.contains("un-triggered"));
        }

        #[test]
        fn test_report_folds_mixed_vet_clearance_and_applies_dual_trigger_precedence() {
            let mut caseload = sample_caseload();
            let mixed_id = "standard:test/rule-mixed".to_string();
            let dual_id = "standard:test/rule-dual".to_string();
            if let Some(disc) = caseload.discovery.as_mut() {
                disc.candidate_canons.push(mixed_id.clone());
                disc.candidate_canons.push(dual_id.clone());
            }
            if let Some(dock) = caseload.docket.as_mut() {
                for id in [&mixed_id, &dual_id] {
                    dock.cases.insert(
                        id.clone(),
                        CanonDocketAssessment {
                            colorability_summary: "docketed".to_string(),
                            colorability_score: 0.9,
                            colorability_status: ColorabilityStatus::Docketed,
                        },
                    );
                    dock.active_docket.push(id.clone());
                }
            }
            if let Some(ev) = caseload.evidence.as_mut() {
                for id in [&mixed_id, &dual_id] {
                    ev.exhibits.insert(
                        id.clone(),
                        vec![ExhibitAssessment {
                            file_path: "src/app.rs".to_string(),
                            admissibility_summary: "admitted".to_string(),
                            admissibility_score: 0.9,
                            admissibility_status: crate::caseload::AdmissibilityStatus::Admitted,
                            chunks: Vec::new(),
                        }],
                    );
                    ev.active_cases.push(id.clone());
                }
            }
            if let Some(vt) = caseload.vetting.as_mut() {
                // Multi-slice mixed clearance: vetted=true, but no single aggregate gate fires.
                vt.cases.insert(
                    mixed_id.clone(),
                    CanonVettingAssessment {
                        vetting_summary: "mixed slice clearance".to_string(),
                        vetting_score: 0.55,
                        evidence_sufficient_score: None,
                        revet_outcome: None,
                        vetting_status: VettingStatus::Vetted,
                        exhibit_scores: BTreeMap::new(),
                        contested_exhibits: Vec::new(),
                        contested_spans: Vec::new(),
                    },
                );
                vt.vetted_cases.push(mixed_id);
                // Contested vetting fixture (vetting_score 0.20 < 0.80); paired with an exception claim on `.dismissal` below.
                vt.cases.insert(
                    dual_id.clone(),
                    CanonVettingAssessment {
                        vetting_summary: "dual trigger".to_string(),
                        vetting_score: 0.20,
                        evidence_sufficient_score: None,
                        revet_outcome: None,
                        vetting_status: VettingStatus::Contested,
                        exhibit_scores: BTreeMap::new(),
                        contested_exhibits: Vec::new(),
                        contested_spans: Vec::new(),
                    },
                );
                vt.contested_cases.push(dual_id.clone());
            }
            if let Some(verd) = caseload.verdict.as_mut() {
                verd.adjudications.push(CanonAdjudication {
                    canon_path: dual_id,
                    compliance_summary: "passed on review".to_string(),
                    compliance_score: 0.92,
                    status: VerdictStatus::Pass,
                    remediation: None,
                    annotations: Vec::new(),
                });
            }
            let model = build_report_model(&caseload, None);
            assert_eq!(model.funnel.vet_prima_facie_compliant, 1);
            assert_eq!(model.funnel.vet_insufficient_evidence, 2);
            assert_eq!(model.funnel.vet_unverified_exception, 0);
            assert_eq!(model.funnel.audit_insufficient_failed, 1);
            assert_eq!(model.funnel.audit_insufficient_passed, 1);
            assert_eq!(model.funnel.audit_exception_passed, 0);
        }

        #[test]
        fn test_report_classifies_unverified_exception_cases() {
            let mut caseload = sample_caseload();
            let cases = [
                ("standard:test/exc-none", 0.90, Some(0.85), None),
                ("standard:test/exc-unsat", 0.90, Some(0.85), Some(0.40)),
                (
                    "standard:test/exc-sat-contested",
                    0.90,
                    Some(0.85),
                    Some(0.95),
                ),
            ];
            for (id, direct, exc, sat) in cases {
                let id_str = id.to_string();
                if let Some(disc) = caseload.discovery.as_mut() {
                    disc.candidate_canons.push(id_str.clone());
                }
                if let Some(dock) = caseload.docket.as_mut() {
                    dock.cases.insert(
                        id_str.clone(),
                        CanonDocketAssessment {
                            colorability_summary: "docketed".to_string(),
                            colorability_score: 0.9,
                            colorability_status: ColorabilityStatus::Docketed,
                        },
                    );
                    dock.active_docket.push(id_str.clone());
                }
                if let Some(ev) = caseload.evidence.as_mut() {
                    ev.exhibits.insert(
                        id_str.clone(),
                        vec![ExhibitAssessment {
                            file_path: "src/app.rs".to_string(),
                            admissibility_summary: "admitted".to_string(),
                            admissibility_score: 0.9,
                            admissibility_status: crate::caseload::AdmissibilityStatus::Admitted,
                            chunks: Vec::new(),
                        }],
                    );
                    ev.active_cases.push(id_str.clone());
                }
                caseload
                    .dismissal
                    .get_or_insert_with(Default::default)
                    .cases
                    .insert(
                        id_str.clone(),
                        crate::caseload::CanonDismissalAssessment {
                            dismissal_summary: "screened".to_string(),
                            disposition: crate::caseload::CaseDismissalDisposition::Retained,
                            dismissal_reason: None,
                            matched_exception_clause: None,
                            construct_present_score: Some(0.90),
                            diff_triggered_score: None,
                            exception_claim_score: exc,
                            exception_satisfied_score: sat,
                            exception_clauses: Vec::new(),
                            exhibits: BTreeMap::new(),
                            dismissed_exhibits: Vec::new(),
                            retained_exhibits: Vec::new(),
                            escalated_exhibits: Vec::new(),
                        },
                    );
                if let Some(vt) = caseload.vetting.as_mut() {
                    vt.cases.insert(
                        id_str.clone(),
                        CanonVettingAssessment {
                            vetting_summary: "contested".to_string(),
                            vetting_score: direct,
                            evidence_sufficient_score: None,
                            revet_outcome: None,
                            vetting_status: VettingStatus::Contested,
                            exhibit_scores: BTreeMap::new(),
                            contested_exhibits: Vec::new(),
                            contested_spans: Vec::new(),
                        },
                    );
                    vt.contested_cases.push(id_str);
                }
            }
            let model = build_report_model(&caseload, None);
            assert_eq!(model.funnel.vet_unverified_exception, 2);
            assert_eq!(model.funnel.vet_insufficient_evidence, 2);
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

    mod vet_truth_table {
        use super::*;
        use std::path::PathBuf;

        fn load_truth_table_caseload() -> Caseload {
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join("tests")
                .join("fixtures")
                .join("caseload-vet-truth-table.json");
            let raw = std::fs::read_to_string(&path).expect("read vet truth-table fixture");
            serde_json::from_str(&raw).expect("deserialize vet truth-table Caseload")
        }

        #[test]
        fn test_vet_truth_table_fixture_projects_all_24_cases_into_five_buckets() {
            let caseload = load_truth_table_caseload();
            let model = build_report_model(&caseload, None);
            let with_exception = model
                .canons
                .iter()
                .filter(|c| c.vet_exception_satisfied_score.is_some())
                .count();
            assert_eq!((model.canons.len(), with_exception), (32, 16));
            assert_eq!(
                model.funnel,
                FunnelCounts {
                    corpus_count: Some(40),
                    untriggered: Some(8),
                    candidates: 32,
                    classify_forwarded: Some(30),
                    classify_pruned: Some(2),
                    docketed: 27,
                    dismissed: 3,
                    admitted_cases: 24,
                    excluded_cases: 3,
                    admitted_exhibits: 24,
                    excluded_exhibits: 3,
                    vetted: 18,
                    contested: 6,
                    vet_insufficient_evidence: 4,
                    vet_unverified_exception: 2,
                    vet_prima_facie_compliant: 3,
                    vet_exception_satisfied: 3,
                    vet_de_facto_compliant: 12,
                    trial_cleared: 0,
                    trial_failed: 0,
                    trial_escalated: 0,
                    audit_passed: 3,
                    audit_failed: 3,
                    audit_insufficient_passed: 2,
                    audit_insufficient_failed: 2,
                    audit_exception_passed: 1,
                    audit_exception_failed: 1,
                }
            );
        }

        #[test]
        fn test_vet_truth_table_fixture_renders_all_five_sankey_bars_and_split_audit_links() {
            let caseload = load_truth_table_caseload();
            let model = build_report_model(&caseload, None);
            let html = render_html(&model);
            assert!(html.contains("aria-label=\"Caseload Sieve Sankey\""));
            assert!(!html.contains("Semantic Exhibit Classification"));
            for needle in [
                ">classify<",
                ">forwarded<",
                ">pruned<",
                "30 candidate(s) forwarded by classify (threshold 0.50)",
                "2 candidate(s) pruned by semantic-class: rules (threshold 0.50)",
                "Pruned (2)",
                "classify pruned",
                "<h2>2. Classify Scores</h2>",
                ">audience:ai</text>",
                ">diataxis:explanation</text>",
                ">diataxis:tutorial</text>",
                ">doc:rfc</text>",
                ">insufficient evidence<",
                ">unverified exception<",
                ">prima facie compliant<",
                ">exception satisfied<",
                ">de facto compliant<",
                "2 insufficient-evidence trial(s) failed compliance",
                "2 insufficient-evidence trial(s) passed compliance",
                "1 unverified-exception trial(s) failed compliance",
                "1 unverified-exception trial(s) passed compliance",
            ] {
                assert!(html.contains(needle), "HTML Sankey missing {needle}");
            }
        }
    }

    mod exhibit_vet_scores {
        use super::*;

        fn sample_multi_exhibit_caseload() -> Caseload {
            let mut caseload = sample_caseload();
            let list = caseload
                .evidence
                .as_mut()
                .expect("evidence")
                .exhibits
                .get_mut("standard:test/rule-a")
                .expect("rule-a exhibits");
            list.push(ExhibitAssessment {
                file_path: "src/absent.rs".to_string(),
                admissibility_score: 0.72,
                admissibility_status: AdmissibilityStatus::Admitted,
                admissibility_summary: "admitted".to_string(),
                chunks: Vec::new(),
            });
            list.push(ExhibitAssessment {
                file_path: "src/excused.rs".to_string(),
                admissibility_score: 0.85,
                admissibility_status: AdmissibilityStatus::Admitted,
                admissibility_summary: "admitted".to_string(),
                chunks: Vec::new(),
            });
            let case = caseload
                .vetting
                .as_mut()
                .expect("vetting")
                .cases
                .get_mut("standard:test/rule-a")
                .expect("rule-a vetting");
            case.exhibit_scores.insert(
                "src/app.rs".to_string(),
                ExhibitVettingScores {
                    vetting_score: 0.25,
                },
            );
            case.exhibit_scores.insert(
                "src/absent.rs".to_string(),
                ExhibitVettingScores {
                    vetting_score: 0.90,
                },
            );
            case.exhibit_scores.insert(
                "src/excused.rs".to_string(),
                ExhibitVettingScores {
                    vetting_score: 0.92,
                },
            );
            caseload
        }

        #[test]
        fn test_multi_exhibit_vet_scores_render_exhibit_card_before_case_card_and_enrich_matrix() {
            let legacy_html = render_html(&build_report_model(&sample_caseload(), None));
            assert!(!legacy_html.contains("Vet Exhibit Scores"));
            assert!(legacy_html.contains("Vet Scores"));
            assert!(!legacy_html.contains("Vet Case Scores"));

            let html = render_html(&build_report_model(&sample_multi_exhibit_caseload(), None));
            let admit_pos = html.find("Admit Scores").expect("Admit Scores");
            let vet_ex_pos = html.find("Vet Exhibit Scores").expect("Vet Exhibit Scores");
            let vet_case_pos = html.find("Vet Case Scores").expect("Vet Case Scores");
            let audit_pos = html.find("Audit Scores").expect("Audit Scores");
            assert!(
                admit_pos < vet_ex_pos && vet_ex_pos < vet_case_pos && vet_case_pos < audit_pos
            );
            for needle in [
                "rule-a x absent.rs",
                "rule-a x excused.rs",
                "rule-a x app.rs",
                "src/absent.rs (admit 0.720) · vet 0.900 (vetted)",
                "src/excused.rs (admit 0.850) · vet 0.920 (vetted)",
                "src/app.rs (admit 0.880) · vet 0.250 (contested)",
            ] {
                assert!(html.contains(needle), "HTML missing {needle}");
            }
        }
    }

    mod admit_chunk_granularity {
        use super::*;

        #[test]
        fn test_admit_chunk_scores_render_chunk_and_exhibit_rows_and_matrix_provenance() {
            let unchunked_html = render_html(&build_report_model(&sample_caseload(), None));
            assert!(unchunked_html.contains(">admissible<"));
            assert!(!unchunked_html.contains(">chunk<"));
            assert!(!unchunked_html.contains("class=\"ex-chunks\""));

            let mut chunked = sample_caseload();
            chunked
                .evidence
                .as_mut()
                .expect("evidence")
                .exhibits
                .get_mut("standard:test/rule-a")
                .expect("rule-a exhibits")[0]
                .chunks = vec![
                crate::caseload::ExhibitChunkAssessment {
                    chunk_index: 1,
                    total_chunks: 4,
                    start_line: Some(1),
                    end_line: Some(400),
                    admissibility_score: 0.08,
                },
                crate::caseload::ExhibitChunkAssessment {
                    chunk_index: 2,
                    total_chunks: 4,
                    start_line: Some(401),
                    end_line: Some(800),
                    admissibility_score: 0.11,
                },
                crate::caseload::ExhibitChunkAssessment {
                    chunk_index: 3,
                    total_chunks: 4,
                    start_line: Some(801),
                    end_line: Some(1318),
                    admissibility_score: 0.14,
                },
                crate::caseload::ExhibitChunkAssessment {
                    chunk_index: 4,
                    total_chunks: 4,
                    start_line: Some(1319),
                    end_line: Some(1411),
                    admissibility_score: 0.88,
                },
            ];

            let html = render_html(&build_report_model(&chunked, None));
            let chunk_row_pos = html.find(">chunk<").expect("chunk row in Admit Scores");
            let exhibit_row_pos = html.find(">exhibit<").expect("exhibit row in Admit Scores");
            assert!(
                chunk_row_pos < exhibit_row_pos,
                "chunk row must render above exhibit row"
            );
            assert!(!html.contains(">admissible<"));
            for needle in [
                "rule-a x app.rs [chunk 1/4 L1-L400] — admit 0.080",
                "rule-a x app.rs [chunk 4/4 L1319-L1411] — admit 0.880 (peak)",
                "rule-a x app.rs — admit 0.880 (max of 4 chunks)",
                "<span class=\"ex-chunks\">4ch</span>",
                "src/app.rs (admit 0.880 · max of 4 chunks: #1 L1-L400 0.080, #2 L401-L800 0.110, #3 L801-L1318 0.140, #4 L1319-L1411 0.880*)",
            ] {
                assert!(html.contains(needle), "HTML missing {needle}");
            }
        }
    }

    mod sankey_empty_stages {
        use super::*;

        #[test]
        fn test_html_sankey_rider_omitted_on_full_run_and_shows_not_run_on_partial() {
            let full = sample_caseload();
            let full_model = build_report_model(&full, None);
            assert!(full_model.executed_stages.audit);
            let full_html = render_html(&full_model);
            assert!(
                !full_html.contains("class=\"sankey-rider\""),
                "full audit run with work must omit sankey-rider"
            );

            let mut partial_vet = sample_caseload();
            partial_vet.verdict = None;
            let partial_model = build_report_model(&partial_vet, None);
            assert!(partial_model.executed_stages.vet);
            assert!(!partial_model.executed_stages.audit);
            let partial_html = render_html(&partial_model);
            assert!(partial_html.contains("<ul class=\"sankey-rider\">"));
            assert!(partial_html.contains("<li><code>not run</code>"));
            assert!(!partial_html.contains("<li><code>skipped</code>"));
        }

        #[test]
        fn test_html_sankey_rider_shows_skipped_and_combined_definitions() {
            let mut all_cleared = sample_caseload();
            let vetting = all_cleared.vetting.as_mut().expect("vetting");
            vetting.contested_cases.clear();
            vetting
                .vetted_cases
                .push("standard:test/rule-a".to_string());
            let case = vetting
                .cases
                .get_mut("standard:test/rule-a")
                .expect("rule-a");
            case.vetting_score = 0.95;
            case.vetting_status = VettingStatus::Vetted;
            all_cleared.verdict = Some(CaseloadVerdict::from_adjudications(Vec::new()));

            let cleared_html = render_html(&build_report_model(&all_cleared, None));
            assert!(cleared_html.contains("<ul class=\"sankey-rider\">"));
            assert!(cleared_html.contains("<li><code>skipped</code>"));
            assert!(!cleared_html.contains("<li><code>not run</code>"));

            let mut pruned_partial = sample_caseload();
            let docket = pruned_partial.docket.as_mut().expect("docket");
            docket.active_docket.clear();
            for case in docket.cases.values_mut() {
                case.colorability_score = 0.10;
                case.colorability_status = ColorabilityStatus::Dismissed;
            }
            pruned_partial.evidence = Some(CaseloadEvidence::default());
            pruned_partial.vetting = Some(CaseloadVetting::default());
            pruned_partial.verdict = None;

            let both_html = render_html(&build_report_model(&pruned_partial, None));
            assert!(both_html.contains("<ul class=\"sankey-rider\">"));
            assert!(both_html.contains("<li><code>not run</code>"));
            assert!(both_html.contains("<li><code>skipped</code>"));
        }
    }

    mod classify_report {
        use super::*;
        use crate::caseload::CaseloadClassification;

        #[test]
        fn test_pipeline_classify_pruning_projects_fate_sankey_and_markdown() {
            let mut caseload = sample_caseload();
            if let Some(disc) = caseload.discovery.as_mut() {
                disc.corpus_count = Some(10);
                disc.candidate_canons
                    .push("standard:test/rule-pruned".to_string());
            }
            let mut scores = BTreeMap::new();
            let mut file_scores = BTreeMap::new();
            file_scores.insert("doc:rfc".to_string(), 0.12);
            scores.insert("src/a.rs".to_string(), file_scores);
            caseload.classification = Some(CaseloadClassification {
                threshold: 0.6,
                scores,
                candidate_canons: Some(vec![
                    "standard:test/rule-a".to_string(),
                    "standard:test/rule-b".to_string(),
                ]),
                active_exhibits: None,
                triggers_join: None,
            });

            let model = build_report_model(&caseload, None);
            assert!(model.executed_stages.classify && model.classification.is_some());
            assert!((model.thresholds.classify - 0.6).abs() < f64::EPSILON);
            assert_eq!(
                (
                    model.funnel.candidates,
                    model.funnel.classify_forwarded,
                    model.funnel.classify_pruned,
                    model.funnel.docketed,
                    model.funnel.dismissed,
                ),
                (3, Some(2), Some(1), 1, 1)
            );
            let pruned = model
                .canons
                .iter()
                .find(|c| c.canon_path == "standard:test/rule-pruned")
                .expect("pruned canon");
            assert_eq!(pruned.fate, CanonFate::ClassifyPruned);

            let html = render_html(&model);
            for needle in [
                ">classify</text>",
                "Pruned (1)",
                "classify pruned",
                "<h2>2. Classify Scores</h2>",
                ">doc:rfc</text>",
                "<h2>3. Docket Scores</h2>",
            ] {
                assert!(html.contains(needle), "HTML missing {needle}");
            }
            assert!(!html.contains("Semantic Exhibit Classification"));

            let md = render_markdown(&model);
            for needle in [
                "CL[\"classify<br/>2 forwarded\"]",
                "CP[\"Pruned<br/>semantic-class\"]",
            ] {
                assert!(md.contains(needle), "Markdown missing {needle}");
            }
            assert!(!md.contains("| `discover` | `classify` |"));
            assert!(!md.contains("### Semantic Exhibit Classification"));
        }

        #[test]
        fn test_standalone_classify_omits_sankey_column_and_preserves_json_scores() {
            let mut scores = BTreeMap::new();
            let mut file_scores = BTreeMap::new();
            file_scores.insert("diataxis:tutorial".to_string(), 0.91);
            scores.insert("docs/guide.md".to_string(), file_scores);

            let caseload = Caseload {
                classification: Some(CaseloadClassification::standalone(0.5, scores)),
                ..Caseload::default()
            };
            let model = build_report_model(&caseload, None);
            assert!(model.executed_stages.classify);
            assert_eq!(model.funnel.classify_forwarded, None);
            assert_eq!(model.funnel.classify_pruned, None);
            assert!(model.classification.is_some());

            let html = render_html(&model);
            assert!(!html.contains(">classify</text>"));
            assert!(!html.contains("Semantic Exhibit Classification"));
            assert!(html.contains("<h2>2. Classify Scores</h2>"));
            assert!(html.contains(">diataxis:tutorial</text>"));

            let md = render_markdown(&model);
            assert!(!md.contains("| `classify` |"));
            assert!(!md.contains("### Semantic Exhibit Classification"));
        }

        #[test]
        fn test_html_report_surfaces_diff_triggered_evidence_sufficient_and_revet_outcome() {
            let mut caseload = sample_caseload();
            caseload.dismissal = Some(
                crate::caseload::CaseloadDismissal::from_cases(BTreeMap::from([(
                    "standard:test/rule-a".to_string(),
                    crate::caseload::CanonDismissalAssessment {
                        dismissal_summary: "Diff unaffected.".to_string(),
                        disposition: crate::caseload::CaseDismissalDisposition::Dismissed,
                        dismissal_reason: Some(crate::caseload::DismissalReason::DiffUnaffected),
                        matched_exception_clause: None,
                        construct_present_score: Some(0.91),
                        diff_triggered_score: Some(0.08),
                        exception_claim_score: Some(0.05),
                        exception_satisfied_score: None,
                        exception_clauses: Vec::new(),
                        exhibits: BTreeMap::new(),
                        dismissed_exhibits: Vec::new(),
                        retained_exhibits: Vec::new(),
                        escalated_exhibits: Vec::new(),
                    },
                )]))
                .with_diff_triggered_threshold(0.20),
            );
            if let Some(vetting) = caseload.vetting.as_mut() {
                vetting.evidence_sufficient_threshold = Some(0.50);
                if let Some(case) = vetting.cases.get_mut("standard:test/rule-a") {
                    case.vetting_score = 0.22;
                    case.evidence_sufficient_score = Some(0.32);
                    case.revet_outcome = Some(crate::caseload::VettingRevetOutcome::Cleared);
                    case.vetting_status = VettingStatus::Vetted;
                }
                vetting.vetted_cases = vec!["standard:test/rule-a".to_string()];
                vetting.contested_cases.clear();
            }

            let model = build_report_model(&caseload, None);
            let rule_a = model
                .canons
                .iter()
                .find(|c| c.canon_path == "standard:test/rule-a")
                .expect("rule-a");
            assert_eq!(rule_a.vet_diff_triggered_score, Some(0.08));
            assert_eq!(rule_a.vet_evidence_sufficient_score, Some(0.32));
            assert_eq!(
                rule_a.vet_revet_outcome,
                Some(crate::caseload::VettingRevetOutcome::Cleared)
            );
            assert_eq!(model.funnel.vet_de_facto_compliant, 1);

            let html = render_html(&model);
            assert!(html.contains(">diff</text>"));
            assert!(html.contains(">evidence</text>"));
            assert!(html.contains("vetted · diff unaffected"));
            assert!(html.contains("re-vet cleared"));
        }
    }
}
