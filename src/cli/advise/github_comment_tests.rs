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
    CaseloadScreening, CaseloadValidation, DiscoveryMode, InquiryKind, ScreeningScores,
};
use crate::cli::advise::{AdviseArgs, run_advise_with_snapshot_and_provider};
use crate::cli::{Cli, Commands};
use crate::discover::WorkspaceSnapshot;
use crate::github::{
    ENV_GITHUB_API_URL, ENV_GITHUB_REPOSITORY, ENV_GITHUB_RUN_ID, ENV_GITHUB_SERVER_URL,
    ENV_GITHUB_TOKEN, GITHUB_ADVISORY_COMMENT_MARKER,
};
use crate::provider::{
    DecisionRequest, DecisionResponse, GenerationRequest, GenerationResponse, ProviderError,
    StructuredModelProvider,
};
use clap::{CommandFactory, Parser};
use serde_json::Value;
use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

type RecordedRequests = Arc<Mutex<Vec<(String, Option<Value>)>>>;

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

struct LoopbackMock {
    addr: SocketAddr,
    requests: RecordedRequests,
    shutdown: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl LoopbackMock {
    fn spawn(responses: Vec<(&'static str, String)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("addr");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let reqs_ref = Arc::clone(&requests);
        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_ref = Arc::clone(&shutdown);

        let handle = thread::spawn(move || {
            let mut iter = responses.into_iter();
            while let Ok((mut stream, _)) = listener.accept() {
                if shutdown_ref.load(Ordering::Acquire) {
                    break;
                }
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .expect("set read timeout");
                let (line, body) = read_req(&mut stream);
                reqs_ref.lock().expect("lock").push((line, body));
                let (status, resp_body) = iter.next().unwrap_or((
                    "500 Internal Server Error",
                    r#"{"message":"unexpected request"}"#.to_string(),
                ));
                let raw = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                stream.write_all(raw.as_bytes()).expect("write");
                stream.flush().expect("flush");
            }
        });

        Self {
            addr,
            requests,
            shutdown,
            handle: Some(handle),
        }
    }

    fn stop_server(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }

    fn finish(mut self) -> Vec<(String, Option<Value>)> {
        self.stop_server();
        self.requests.lock().expect("lock").clone()
    }
}

impl Drop for LoopbackMock {
    fn drop(&mut self) {
        self.stop_server();
    }
}

fn read_req(stream: &mut TcpStream) -> (String, Option<Value>) {
    let mut reader = BufReader::new(stream.try_clone().expect("clone"));
    let mut line = String::new();
    reader.read_line(&mut line).expect("read line");
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        reader.read_line(&mut h).expect("read header");
        if h == "\r\n" || h == "\n" || h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
        {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    let body = if len > 0 {
        let mut buf = vec![0u8; len];
        reader.read_exact(&mut buf).expect("read body");
        Some(serde_json::from_slice(&buf).expect("parse json"))
    } else {
        None
    };
    (line.trim().to_string(), body)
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
        let mock = LoopbackMock::spawn(vec![
            ("200 OK", "[]".to_string()),
            (
                "201 Created",
                r#"{"id":901,"html_url":"https://github.com/PAIR-code/canon-clerk/issues/399#issuecomment-901"}"#
                    .to_string(),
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
            reqs[0].0,
            "GET /repos/PAIR-code/canon-clerk/issues/399/comments?per_page=100 HTTP/1.1"
        );
        assert_eq!(
            reqs[1].0,
            "POST /repos/PAIR-code/canon-clerk/issues/399/comments HTTP/1.1"
        );
        let posted = reqs[1].1.as_ref().unwrap()["body"].as_str().unwrap();
        assert!(posted.starts_with(GITHUB_ADVISORY_COMMENT_MARKER));
        assert!(posted.contains("Preserve idempotency"));
        assert!(posted.contains("/actions/runs/112233/job/7788"));
    }

    #[test]
    fn test_advise_flushes_output_caseload_before_github_api_error() {
        let mock = LoopbackMock::spawn(vec![(
            "500 Internal Server Error",
            r#"{"message":"GitHub outage"}"#.to_string(),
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

    #[test]
    fn test_build_issue_comment_action_covers_adversarial_validation_and_short_circuits() {
        let validation_failed = Caseload::new().with_validation(CaseloadValidation {
            has_errors: true,
            results: Default::default(),
        });
        assert!(
            build_issue_comment_action(&validation_failed)
                .unwrap()
                .is_none()
        );

        let adversarial = Caseload::new().with_screening(CaseloadScreening {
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
        assert!(build_issue_comment_action(&adversarial).unwrap().is_none());

        let out_of_scope = Caseload::new().with_screening(CaseloadScreening {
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
        assert!(matches!(
            build_issue_comment_action(&out_of_scope).unwrap(),
            Some(IssueCommentAction::ClearIfPresent(msg)) if msg.contains("out_of_scope")
        ));

        let zero_candidates = Caseload::new().with_discovery(CaseloadDiscovery {
            mode: DiscoveryMode::AllCanons,
            candidate_canons: Vec::new(),
            ..CaseloadDiscovery::default()
        });
        assert!(matches!(
            build_issue_comment_action(&zero_candidates).unwrap(),
            Some(IssueCommentAction::ClearIfPresent(_))
        ));

        let zero_applicable =
            Caseload::new().with_advisory(CaseloadAdvisory::empty(None, Vec::new()));
        assert!(matches!(
            build_issue_comment_action(&zero_applicable).unwrap(),
            Some(IssueCommentAction::ClearIfPresent(_))
        ));

        let all_baseline = Caseload::new().with_advisory(CaseloadAdvisory::all_baseline(
            Some(InquiryKind::ChangeProposal),
            Vec::new(),
            vec!["canons/standard/baseline.md".to_string()],
        ));
        assert!(matches!(
            build_issue_comment_action(&all_baseline).unwrap(),
            Some(IssueCommentAction::ClearIfPresent(msg)) if msg.contains("baseline")
        ));
    }
}
