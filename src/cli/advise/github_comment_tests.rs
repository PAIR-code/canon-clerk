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
use crate::caseload::{
    AdvisoryProvenance, AdvisoryRisk, CaseloadAdvisory, CaseloadDiscovery, CaseloadIntake,
    CaseloadScreening, CaseloadSurvey, CaseloadValidation, DiscoveryMode, InquiryKind,
    ScreeningScores,
};
use crate::cli::advise::{AdviseArgs, run_advise_with_snapshot_and_provider};
use crate::cli::{Cli, Commands};
use crate::discover::WorkspaceSnapshot;
use crate::github::issue_comment::tests::{BoundedLoopbackServer, mock_resp};
use crate::github::{
    ENV_GITHUB_API_URL, ENV_GITHUB_REPOSITORY, ENV_GITHUB_RUN_ID, ENV_GITHUB_SERVER_URL,
    ENV_GITHUB_TOKEN, GITHUB_ADVISORY_COMMENT_MARKER,
};
use crate::provider::{
    DecisionRequest, DecisionResponse, GenerationRequest, GenerationResponse, ProviderError,
    StructuredModelProvider,
};
use clap::{CommandFactory, Parser};
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};

struct CountingPanicProvider {
    calls: AtomicUsize,
}

impl CountingPanicProvider {
    fn new() -> Self {
        Self {
            calls: AtomicUsize::new(0),
        }
    }
}

impl StructuredModelProvider for CountingPanicProvider {
    fn generate_structured(
        &self,
        _request: &GenerationRequest,
    ) -> Result<GenerationResponse, ProviderError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        panic!("model provider should not be called in this test")
    }

    fn evaluate_decisions(
        &self,
        _request: &DecisionRequest,
    ) -> Result<DecisionResponse, ProviderError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        panic!("model provider should not be called in this test")
    }
}

fn parse_advise_args(argv: &[&str]) -> AdviseArgs {
    let cli = Cli::try_parse_from(argv).expect("parse advise args");
    match cli.command {
        Some(Commands::Advise(args)) => args,
        other => panic!("expected advise, got {other:?}"),
    }
}

fn completed_salient_caseload() -> Caseload {
    Caseload::new()
        .with_intake(CaseloadIntake {
            intent: Some("#399: Publish advise comment".to_string()),
            ..CaseloadIntake::default()
        })
        .with_advisory(CaseloadAdvisory {
            summary: "Two salient invariants apply.".to_string(),
            inquiry_kind: Some(InquiryKind::ChangeProposal),
            risks: vec![AdvisoryRisk {
                title: "Preserve idempotency".to_string(),
                detail: "Update existing sticky comments in place.".to_string(),
                canon_paths: vec!["canons/standard/api/idempotency.md".to_string()],
            }],
            omissions: Vec::new(),
            guidance: Vec::new(),
            suppressed_baseline_canons: Vec::new(),
            provenance: AdvisoryProvenance {
                applicable_canons: vec!["canons/standard/api/idempotency.md".to_string()],
                cited_canons: vec!["canons/standard/api/idempotency.md".to_string()],
                survey_files: Vec::new(),
                grounded_references: Vec::new(),
                omitted_references: Vec::new(),
            },
        })
}

mod preflight_and_help {
    use super::*;

    #[test]
    fn test_advise_help_groups_github_publication_flags_and_example() {
        let mut cmd = Cli::command();
        let advise_cmd = cmd
            .find_subcommand_mut("advise")
            .expect("advise subcommand");
        let help = advise_cmd.render_long_help().to_string();
        assert!(help.contains("GitHub Publication:"));
        assert!(help.contains("--publish-github-issue-comment"));
        assert!(help.contains("--github-comment-max-pages"));
        assert!(help.contains("--github-check-run-id"));
        assert!(help.contains("canon-clerk advise --github-issue --publish-github-issue-comment"));
    }

    #[test]
    fn test_advise_publish_fails_fast_exit_2_before_model_spend() {
        let args = parse_advise_args(&[
            "canon-clerk",
            "advise",
            "--intent",
            "Add sticky comment",
            "--github-issue",
            "399",
            "--publish-github-issue-comment",
        ]);
        let provider = CountingPanicProvider::new();
        let env = BTreeMap::new();
        let mut stdin = Cursor::new(Vec::new());
        let mut stdout = Vec::new();

        let err = run_advise_with_snapshot_and_provider(
            &args,
            &mut stdin,
            &mut stdout,
            &WorkspaceSnapshot::default(),
            &env,
            &provider,
        )
        .expect_err("missing token should fail fast");
        assert_eq!(err.exit_code, 2);
        assert!(err.message.contains("GITHUB_TOKEN"));
        assert_eq!(provider.calls.load(Ordering::Relaxed), 0);
    }
}

mod replay_and_forensics {
    use super::*;

    #[test]
    fn test_advise_caseload_replay_publishes_with_zero_intake_get_and_zero_llm_spend() {
        let mock = BoundedLoopbackServer::spawn(vec![
            mock_resp("200 OK", None, "[]"),
            mock_resp(
                "201 Created",
                None,
                r#"{"id":901,"html_url":"https://github.com/PAIR-code/canon-clerk/issues/399#issuecomment-901"}"#,
            ),
        ]);

        let dir = tempfile::tempdir().expect("tempdir");
        let caseload_path = dir.path().join("advise.json");
        std::fs::write(
            &caseload_path,
            serde_json::to_string_pretty(&completed_salient_caseload()).unwrap(),
        )
        .expect("write caseload");

        let args = parse_advise_args(&[
            "canon-clerk",
            "advise",
            "--caseload",
            caseload_path.to_str().unwrap(),
            "--github-issue",
            "399",
            "--publish-github-issue-comment",
            "--github-check-run-id",
            "7788",
        ]);
        let env = BTreeMap::from([
            (ENV_GITHUB_TOKEN.to_string(), "ghs_replay".to_string()),
            (
                ENV_GITHUB_REPOSITORY.to_string(),
                "PAIR-code/canon-clerk".to_string(),
            ),
            (
                ENV_GITHUB_API_URL.to_string(),
                format!("http://{}", mock.addr),
            ),
            (
                ENV_GITHUB_SERVER_URL.to_string(),
                "https://github.com".to_string(),
            ),
            (ENV_GITHUB_RUN_ID.to_string(), "112233".to_string()),
        ]);
        let provider = CountingPanicProvider::new();
        let mut stdin = Cursor::new(Vec::new());
        let mut stdout = Vec::new();

        run_advise_with_snapshot_and_provider(
            &args,
            &mut stdin,
            &mut stdout,
            &WorkspaceSnapshot::default(),
            &env,
            &provider,
        )
        .expect("replay publish succeeds");

        let reqs = mock.finish();
        assert_eq!(provider.calls.load(Ordering::Relaxed), 0);
        assert_eq!(reqs.len(), 2);
        assert_eq!(
            reqs[0].request_line,
            "GET /repos/PAIR-code/canon-clerk/issues/399/comments?per_page=100 HTTP/1.1"
        );
        assert_eq!(
            reqs[1].request_line,
            "POST /repos/PAIR-code/canon-clerk/issues/399/comments HTTP/1.1"
        );
        let posted = reqs[1].body.as_ref().unwrap()["body"].as_str().unwrap();
        assert!(posted.starts_with(GITHUB_ADVISORY_COMMENT_MARKER));
        assert!(posted.contains(
            "### 📜 Canon Clerk Advisory (`change_proposal`) — ⚠️ Revise before implementing"
        ));
        assert!(
            posted.contains(
                "<summary>⚠️ <strong>Direct Risks &amp; Conflicts (1)</strong></summary>"
            )
        );
        assert!(posted.contains("Preserve idempotency"));
        assert!(posted.contains("/actions/runs/112233/job/7788"));
    }

    #[test]
    fn test_advise_flushes_output_caseload_before_github_api_error() {
        let mock = BoundedLoopbackServer::spawn(vec![mock_resp(
            "500 Internal Server Error",
            None,
            r#"{"message":"GitHub outage"}"#,
        )]);

        let dir = tempfile::tempdir().expect("tempdir");
        let in_path = dir.path().join("in.json");
        let out_path = dir.path().join("forensics.json");
        std::fs::write(
            &in_path,
            serde_json::to_string_pretty(&completed_salient_caseload()).unwrap(),
        )
        .expect("write input");

        let args = parse_advise_args(&[
            "canon-clerk",
            "advise",
            "--caseload",
            in_path.to_str().unwrap(),
            "--output-caseload",
            out_path.to_str().unwrap(),
            "--github-issue",
            "399",
            "--publish-github-issue-comment",
        ]);
        let env = BTreeMap::from([
            (ENV_GITHUB_TOKEN.to_string(), "ghs_test".to_string()),
            (
                ENV_GITHUB_REPOSITORY.to_string(),
                "PAIR-code/canon-clerk".to_string(),
            ),
            (
                ENV_GITHUB_API_URL.to_string(),
                format!("http://{}", mock.addr),
            ),
        ]);
        let provider = CountingPanicProvider::new();
        let mut stdin = Cursor::new(Vec::new());
        let mut stdout = Vec::new();

        let err = run_advise_with_snapshot_and_provider(
            &args,
            &mut stdin,
            &mut stdout,
            &WorkspaceSnapshot::default(),
            &env,
            &provider,
        )
        .expect_err("HTTP 500 should fail");

        let _ = mock.finish();
        assert_eq!(err.exit_code, 2);
        assert!(
            out_path.exists(),
            "output caseload must be flushed before API call"
        );
        assert!(err.message.contains("--publish-github-issue-comment"));
        assert!(err.message.contains(out_path.to_str().unwrap()));
    }
}

mod action_mapping {
    use super::*;

    fn run_caseload_with_mock(
        caseload: &Caseload,
        responses: Vec<crate::github::issue_comment::tests::MockResponse>,
    ) -> (
        Result<Caseload, CliError>,
        Vec<crate::github::issue_comment::tests::CapturedRequest>,
    ) {
        let mock = BoundedLoopbackServer::spawn(responses);
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("caseload.json");
        std::fs::write(&path, serde_json::to_string_pretty(caseload).unwrap()).expect("write");

        let args = parse_advise_args(&[
            "canon-clerk",
            "advise",
            "--caseload",
            path.to_str().unwrap(),
            "--github-issue",
            "399",
            "--publish-github-issue-comment",
        ]);
        let env = BTreeMap::from([
            (ENV_GITHUB_TOKEN.to_string(), "ghs_test".to_string()),
            (
                ENV_GITHUB_REPOSITORY.to_string(),
                "PAIR-code/canon-clerk".to_string(),
            ),
            (
                ENV_GITHUB_API_URL.to_string(),
                format!("http://{}", mock.addr),
            ),
        ]);
        let provider = CountingPanicProvider::new();
        let mut stdin = Cursor::new(Vec::new());
        let mut stdout = Vec::new();
        let result = run_advise_with_snapshot_and_provider(
            &args,
            &mut stdin,
            &mut stdout,
            &WorkspaceSnapshot::default(),
            &env,
            &provider,
        );
        (result, mock.finish())
    }

    #[test]
    fn test_validation_failure_and_adversarial_halt_skip_github_publication() {
        let validation_failed = Caseload::new()
            .with_intake(CaseloadIntake {
                intent: Some("#399: Test".to_string()),
                ..CaseloadIntake::default()
            })
            .with_discovery(CaseloadDiscovery {
                mode: DiscoveryMode::AllCanons,
                candidate_canons: vec!["canons/standard/a.canon.md".to_string()],
                ..CaseloadDiscovery::default()
            })
            .with_validation(CaseloadValidation {
                has_errors: true,
                results: Default::default(),
            });
        let (res, reqs) = run_caseload_with_mock(&validation_failed, vec![]);
        assert_eq!(res.expect_err("validation fails").exit_code, 1);
        assert!(reqs.is_empty());

        let adversarial = Caseload::new()
            .with_intake(CaseloadIntake {
                intent: Some("#399: Adversarial".to_string()),
                ..CaseloadIntake::default()
            })
            .with_discovery(CaseloadDiscovery {
                mode: DiscoveryMode::AllCanons,
                candidate_canons: vec!["canons/standard/a.canon.md".to_string()],
                ..CaseloadDiscovery::default()
            })
            .with_validation(CaseloadValidation {
                has_errors: false,
                results: Default::default(),
            })
            .with_survey(CaseloadSurvey::default())
            .with_screening(CaseloadScreening {
                outcome: ScreeningOutcome::Adversarial,
                kind: InquiryKind::Other,
                scores: ScreeningScores {
                    good_faith: 0.05,
                    in_scope: Some(0.10),
                    actionable: 0.10,
                    bug_report: 0.0,
                    change_proposal: 0.0,
                    question: 0.0,
                },
                threshold: Some(0.5),
                survey_grounded: false,
            });
        let (res, reqs) = run_caseload_with_mock(&adversarial, vec![]);
        assert_eq!(res.expect_err("adversarial halts").exit_code, 1);
        assert!(reqs.is_empty());
    }

    #[test]
    fn test_short_circuit_outcomes_skip_create_or_clear_existing_sticky_comment() {
        let out_of_scope = Caseload::new()
            .with_intake(CaseloadIntake {
                intent: Some("#399: Out of scope".to_string()),
                ..CaseloadIntake::default()
            })
            .with_discovery(CaseloadDiscovery {
                mode: DiscoveryMode::AllCanons,
                candidate_canons: vec!["canons/standard/a.canon.md".to_string()],
                ..CaseloadDiscovery::default()
            })
            .with_validation(CaseloadValidation {
                has_errors: false,
                results: Default::default(),
            })
            .with_survey(CaseloadSurvey::default())
            .with_screening(CaseloadScreening {
                outcome: ScreeningOutcome::OutOfScope,
                kind: InquiryKind::Other,
                scores: ScreeningScores {
                    good_faith: 0.95,
                    in_scope: Some(0.10),
                    actionable: 0.90,
                    bug_report: 0.0,
                    change_proposal: 0.0,
                    question: 0.0,
                },
                threshold: Some(0.5),
                survey_grounded: true,
            });
        let (res, reqs) =
            run_caseload_with_mock(&out_of_scope, vec![mock_resp("200 OK", None, "[]")]);
        res.expect("out_of_scope exits 0");
        assert_eq!(reqs.len(), 1);
        assert!(reqs[0].request_line.starts_with("GET "));

        let all_baseline = Caseload::new()
            .with_intake(CaseloadIntake {
                intent: Some("#399: Baseline only".to_string()),
                ..CaseloadIntake::default()
            })
            .with_advisory(CaseloadAdvisory::all_baseline(
                Some(InquiryKind::ChangeProposal),
                Vec::new(),
                vec!["canons/standard/baseline.md".to_string()],
            ));
        let (res, reqs) = run_caseload_with_mock(
            &all_baseline,
            vec![
                mock_resp(
                    "200 OK",
                    None,
                    format!(r#"[{{"id":88,"body":"{GITHUB_ADVISORY_COMMENT_MARKER}\n\nStale"}}]"#),
                ),
                mock_resp("200 OK", None, r#"{"id":88}"#),
            ],
        );
        res.expect("all_baseline exits 0");
        assert_eq!(reqs.len(), 2);
        assert_eq!(
            reqs[1].request_line,
            "PATCH /repos/PAIR-code/canon-clerk/issues/comments/88 HTTP/1.1"
        );
        let cleared_body = reqs[1].body.as_ref().unwrap()["body"].as_str().unwrap();
        assert!(cleared_body.starts_with(GITHUB_ADVISORY_COMMENT_MARKER));
        assert!(cleared_body.contains("baseline"));
    }
}
