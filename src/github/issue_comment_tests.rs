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
use crate::github::{ENV_CANON_CLERK_GITHUB_CHECK_RUN_ID, ENV_GITHUB_EVENT_PATH};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone)]
pub(crate) struct CapturedRequest {
    pub(crate) request_line: String,
    pub(crate) headers: String,
    pub(crate) body: Option<Value>,
}

pub(crate) struct MockResponse {
    pub(crate) status: &'static str,
    pub(crate) link_header: Option<String>,
    pub(crate) body: String,
}

pub(crate) fn mock_resp(
    status: &'static str,
    link: Option<String>,
    body: impl Into<String>,
) -> MockResponse {
    MockResponse {
        status,
        link_header: link,
        body: body.into(),
    }
}

fn next_link(addr: SocketAddr, page: usize) -> Option<String> {
    Some(format!(
        "<http://{addr}/repos/PAIR-code/canon-clerk/issues/399/comments?per_page=100&page={page}>; rel=\"next\""
    ))
}

/// Minimal zero-dependency loopback HTTP responder shared across GitHub issue comment tests
/// (avoiding external HTTP mock dev-dependencies in Cargo.lock).
pub(crate) struct BoundedLoopbackServer {
    pub(crate) addr: SocketAddr,
    captured: Arc<Mutex<Vec<CapturedRequest>>>,
    shutdown: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl BoundedLoopbackServer {
    pub(crate) fn spawn(responses: Vec<MockResponse>) -> Self {
        Self::spawn_with(|_| responses)
    }

    pub(crate) fn spawn_with<F: FnOnce(SocketAddr) -> Vec<MockResponse>>(build: F) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let responses = build(addr);
        let captured = Arc::new(Mutex::new(Vec::<CapturedRequest>::new()));
        let captured_ref = Arc::clone(&captured);
        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_ref = Arc::clone(&shutdown);

        let handle = thread::spawn(move || {
            let mut resp_iter = responses.into_iter();
            while let Ok((mut stream, _)) = listener.accept() {
                if shutdown_ref.load(Ordering::Acquire) {
                    break;
                }
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .expect("set read timeout");
                let req = read_http_request(&mut stream);
                captured_ref.lock().expect("lock").push(req);
                if let Some(resp) = resp_iter.next() {
                    write_http_response(
                        &mut stream,
                        resp.status,
                        resp.link_header.as_deref(),
                        &resp.body,
                    );
                } else {
                    write_http_response(
                        &mut stream,
                        "500 Internal Server Error",
                        None,
                        r#"{"message":"unexpected extra request"}"#,
                    );
                }
            }
        });

        Self {
            addr,
            captured,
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
    pub(crate) fn finish(mut self) -> Vec<CapturedRequest> {
        self.stop_server();
        self.captured.lock().expect("lock").clone()
    }
}
impl Drop for BoundedLoopbackServer {
    fn drop(&mut self) {
        self.stop_server();
    }
}

fn read_http_request(stream: &mut TcpStream) -> CapturedRequest {
    let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
    let mut request_line = String::new();
    reader
        .read_line(&mut request_line)
        .expect("read request line");

    let mut headers = String::new();
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).expect("read header line");
        if line == "\r\n" || line == "\n" || line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
        {
            content_length = v.trim().parse().unwrap_or(0);
        }
        headers.push_str(&line);
    }

    let body = if content_length > 0 {
        let mut buf = vec![0u8; content_length];
        reader.read_exact(&mut buf).expect("read request body");
        Some(serde_json::from_slice(&buf).expect("parse JSON body"))
    } else {
        None
    };

    CapturedRequest {
        request_line: request_line.trim().to_string(),
        headers,
        body,
    }
}

fn write_http_response(
    stream: &mut TcpStream,
    status: &str,
    link_header: Option<&str>,
    body: &str,
) {
    let link_line = link_header
        .map(|val| format!("Link: {val}\r\n"))
        .unwrap_or_default();
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{link_line}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(resp.as_bytes()).expect("write response");
    stream.flush().expect("flush response");
}

fn sample_target(
    addr: SocketAddr,
    max_pages: usize,
    run_url: Option<&str>,
) -> GithubIssueCommentTarget {
    GithubIssueCommentTarget {
        issue: GithubIssueTarget {
            api_base_url: format!("http://{addr}"),
            owner: "PAIR-code".to_string(),
            repo: "canon-clerk".to_string(),
            issue_number: NonZeroU64::new(399).unwrap(),
            token: "ghs_test_token".to_string(),
        },
        max_pages: NonZeroUsize::new(max_pages).unwrap(),
        run_url: run_url.map(|u| Url::parse(u).expect("valid test url")),
    }
}

mod target_resolution {
    use super::*;

    #[test]
    fn test_resolve_target_fails_fast_on_missing_token_repo_or_issue() {
        let empty_env = BTreeMap::new();
        let inputs = GithubIssueCommentTargetInputs {
            issue_number_flag: NonZeroU64::new(399),
            ..GithubIssueCommentTargetInputs::default()
        };
        let err = resolve_github_issue_comment_target(inputs, &empty_env)
            .expect_err("missing token should fail");
        assert!(err.to_string().contains("GITHUB_TOKEN"));
        assert!(err.to_string().contains("issues: write"));

        let mut env = BTreeMap::from([(ENV_GH_TOKEN.to_string(), "ghp_fallback".to_string())]);
        let err = resolve_github_issue_comment_target(inputs, &env)
            .expect_err("missing repo should fail");
        assert!(err.to_string().contains("GITHUB_REPOSITORY"));

        env.insert(
            ENV_GITHUB_REPOSITORY.to_string(),
            "PAIR-code/canon-clerk".to_string(),
        );
        let err =
            resolve_github_issue_comment_target(GithubIssueCommentTargetInputs::default(), &env)
                .expect_err("missing issue number should fail");
        assert!(err.to_string().contains("GITHUB_EVENT_PATH"));
    }

    #[test]
    fn test_resolve_target_from_event_path_env_fallbacks_and_actions_run_url() {
        let dir = tempfile::tempdir().expect("tempdir");
        let event_path = dir.path().join("event.json");
        std::fs::write(&event_path, r#"{"issue":{"number":412,"title":"Test"}}"#)
            .expect("write event");

        let mut env = BTreeMap::from([
            (ENV_GITHUB_TOKEN.to_string(), "ghs_token".to_string()),
            (
                ENV_GITHUB_REPOSITORY.to_string(),
                "PAIR-code/canon-clerk".to_string(),
            ),
            (
                ENV_GITHUB_EVENT_PATH.to_string(),
                event_path.to_string_lossy().to_string(),
            ),
            (
                ENV_GITHUB_SERVER_URL.to_string(),
                "https://github.com".to_string(),
            ),
            (ENV_GITHUB_RUN_ID.to_string(), "998877".to_string()),
            (
                ENV_CANON_CLERK_GITHUB_COMMENT_MAX_PAGES.to_string(),
                "7".to_string(),
            ),
        ]);

        let target_run_only =
            resolve_github_issue_comment_target(GithubIssueCommentTargetInputs::default(), &env)
                .expect("resolve run url");
        assert_eq!(target_run_only.issue.issue_number.get(), 412);
        assert_eq!(target_run_only.max_pages.get(), 7);
        assert_eq!(
            target_run_only.run_url.as_ref().map(Url::as_str),
            Some("https://github.com/PAIR-code/canon-clerk/actions/runs/998877")
        );

        env.insert(
            ENV_CANON_CLERK_GITHUB_CHECK_RUN_ID.to_string(),
            "554433".to_string(),
        );
        let target_job = resolve_github_issue_comment_target(
            GithubIssueCommentTargetInputs {
                max_pages_flag: NonZeroUsize::new(4),
                ..GithubIssueCommentTargetInputs::default()
            },
            &env,
        )
        .expect("resolve job url");
        assert_eq!(target_job.max_pages.get(), 4);
        assert_eq!(
            target_job.run_url.as_ref().map(Url::as_str),
            Some("https://github.com/PAIR-code/canon-clerk/actions/runs/998877/job/554433")
        );
    }
}

mod comment_formatting {
    use super::*;

    #[test]
    fn test_truncation_preserves_unicode_marker_and_provenance_footer() {
        let huge_body = "🦀".repeat(GITHUB_CHECKS_MAX_OUTPUT_CHARS + 500);
        let run_url =
            Url::parse("https://github.com/PAIR-code/canon-clerk/actions/runs/12345/job/67890")
                .expect("valid url");
        let formatted = format_advisory_issue_comment_body(&huge_body, Some(&run_url));

        assert!(formatted.chars().count() <= GITHUB_CHECKS_MAX_OUTPUT_CHARS);
        assert!(formatted.starts_with(GITHUB_ADVISORY_COMMENT_MARKER));
        assert!(
            formatted.contains("truncated to fit GitHub's 65,535-character Issue comment limit")
        );
        assert!(formatted.contains(
            "[View job logs](https://github.com/PAIR-code/canon-clerk/actions/runs/12345/job/67890)"
        ));
    }
}

mod loopback_publication {
    use super::*;

    #[test]
    fn test_loopback_initial_post_when_no_sticky_comment_exists() {
        let server = BoundedLoopbackServer::spawn(vec![
            mock_resp(
                "200 OK",
                None,
                r#"[{"id":10,"body":"Human comment without marker"}]"#,
            ),
            mock_resp(
                "201 Created",
                None,
                r#"{"id":701,"html_url":"https://github.com/PAIR-code/canon-clerk/issues/399#issuecomment-701"}"#,
            ),
        ]);

        let target = sample_target(
            server.addr,
            10,
            Some("https://github.com/PAIR-code/canon-clerk/actions/runs/42/job/99"),
        );
        let client = GithubChecksClient::with_timeout(Duration::from_secs(5));
        let published = client
            .publish_issue_comment(
                &target,
                &IssueCommentAction::Upsert("## Advisory\n\nBe careful.".into()),
            )
            .expect("create comment");

        let reqs = server.finish();
        assert_eq!(published.outcome, IssueCommentOutcome::Created);
        assert_eq!(published.comment_id, Some(701));
        assert_eq!(published.pages_scanned, 1);
        assert_eq!(published.requests_sent, 2);
        assert!(!published.hit_page_cap);

        assert_eq!(reqs.len(), 2);
        assert_eq!(
            reqs[0].request_line,
            "GET /repos/PAIR-code/canon-clerk/issues/399/comments?per_page=100 HTTP/1.1"
        );
        assert_eq!(
            reqs[1].request_line,
            "POST /repos/PAIR-code/canon-clerk/issues/399/comments HTTP/1.1"
        );
        let lower_headers = reqs[1].headers.to_ascii_lowercase();
        assert!(lower_headers.contains("authorization: bearer ghs_test_token"));
        assert!(lower_headers.contains("x-github-api-version: 2022-11-28"));

        let posted_body = reqs[1].body.as_ref().unwrap()["body"].as_str().unwrap();
        assert!(posted_body.starts_with(GITHUB_ADVISORY_COMMENT_MARKER));
        assert!(posted_body.contains("## Advisory"));
        assert!(posted_body.contains(
            "[View job logs](https://github.com/PAIR-code/canon-clerk/actions/runs/42/job/99)"
        ));
    }

    #[test]
    fn test_loopback_paginated_lookup_stops_early_and_patches_in_place() {
        let server = BoundedLoopbackServer::spawn_with(|addr| {
            vec![
                mock_resp(
                    "200 OK",
                    next_link(addr, 2),
                    r#"[{"id":11,"body":"First"}]"#,
                ),
                mock_resp(
                    "200 OK",
                    next_link(addr, 3),
                    format!(r#"[{{"id":22,"body":"{GITHUB_ADVISORY_COMMENT_MARKER}\n\nOld"}}]"#),
                ),
                mock_resp("200 OK", None, r#"{"id":22}"#),
            ]
        });

        let target = sample_target(server.addr, 5, None);
        let client = GithubChecksClient::with_timeout(Duration::from_secs(5));
        let published = client
            .publish_issue_comment(&target, &IssueCommentAction::Upsert("Updated brief".into()))
            .expect("patch comment");

        let reqs = server.finish();
        assert_eq!(published.outcome, IssueCommentOutcome::Updated);
        assert_eq!(published.comment_id, Some(22));
        assert_eq!(published.pages_scanned, 2);
        assert_eq!(published.requests_sent, 3);
        assert!(!published.hit_page_cap);
        assert_eq!(reqs.len(), 3);
        assert_eq!(
            reqs[2].request_line,
            "PATCH /repos/PAIR-code/canon-clerk/issues/comments/22 HTTP/1.1"
        );
    }

    #[test]
    fn test_loopback_clear_if_present_skips_post_or_patches_existing() {
        let server = BoundedLoopbackServer::spawn(vec![mock_resp(
            "200 OK",
            None,
            r#"[{"id":10,"body":"Regular comment"}]"#,
        )]);
        let target = sample_target(server.addr, 10, None);
        let client = GithubChecksClient::with_timeout(Duration::from_secs(5));
        let skipped = client
            .publish_issue_comment(
                &target,
                &IssueCommentAction::ClearIfPresent("Cleared".into()),
            )
            .expect("skip clear");
        let reqs = server.finish();
        assert_eq!(skipped.outcome, IssueCommentOutcome::SkippedNoExisting);
        assert_eq!(skipped.requests_sent, 1);
        assert_eq!(reqs.len(), 1);

        let server = BoundedLoopbackServer::spawn(vec![
            mock_resp(
                "200 OK",
                None,
                format!(r#"[{{"id":55,"body":"{GITHUB_ADVISORY_COMMENT_MARKER}\n\nStale"}}]"#),
            ),
            mock_resp("200 OK", None, r#"{"id":55}"#),
        ]);
        let target = sample_target(
            server.addr,
            10,
            Some("https://github.com/PAIR-code/canon-clerk/actions/runs/77"),
        );
        let cleared = client
            .publish_issue_comment(
                &target,
                &IssueCommentAction::ClearIfPresent("Prior Canon Clerk advisory cleared.".into()),
            )
            .expect("clear existing");
        let reqs = server.finish();
        assert_eq!(cleared.outcome, IssueCommentOutcome::Cleared);
        assert_eq!(cleared.comment_id, Some(55));
        assert_eq!(reqs.len(), 2);
        assert_eq!(
            reqs[1].request_line,
            "PATCH /repos/PAIR-code/canon-clerk/issues/comments/55 HTTP/1.1"
        );
        let body = reqs[1].body.as_ref().unwrap()["body"].as_str().unwrap();
        assert!(body.starts_with(GITHUB_ADVISORY_COMMENT_MARKER));
        assert!(body.contains("Prior Canon Clerk advisory cleared."));
        assert!(body.contains(
            "[View workflow run](https://github.com/PAIR-code/canon-clerk/actions/runs/77)"
        ));
    }

    #[test]
    fn test_loopback_max_pages_cap_stops_pagination_and_sets_flag() {
        let server = BoundedLoopbackServer::spawn_with(|addr| {
            vec![
                mock_resp(
                    "200 OK",
                    next_link(addr, 2),
                    r#"[{"id":1,"body":"Page 1"}]"#,
                ),
                mock_resp(
                    "200 OK",
                    next_link(addr, 3),
                    r#"[{"id":2,"body":"Page 2"}]"#,
                ),
            ]
        });

        let target = sample_target(server.addr, 2, None);
        let client = GithubChecksClient::with_timeout(Duration::from_secs(5));
        let skipped = client
            .publish_issue_comment(
                &target,
                &IssueCommentAction::ClearIfPresent("Cleared".into()),
            )
            .expect("stops at page cap");

        let reqs = server.finish();
        assert_eq!(reqs.len(), 2);
        assert_eq!(skipped.pages_scanned, 2);
        assert!(skipped.hit_page_cap);
        assert_eq!(skipped.outcome, IssueCommentOutcome::SkippedNoExisting);
    }
}
