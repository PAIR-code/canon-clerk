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

//! Idempotent, replaceable GitHub Issue advisory comment publication (`docs/architecture/github.md` §8).

use super::client::{GITHUB_API_ACCEPT, extract_github_error_message};
use super::client_pr::resolve_check_run_id;
use super::commits::parse_next_link_header;
use super::issue_inquiry::parse_issue_context_from_event_path;
use super::{
    DEFAULT_GITHUB_API_URL, ENV_GH_TOKEN, ENV_GITHUB_API_URL, ENV_GITHUB_REPOSITORY,
    ENV_GITHUB_TOKEN, GITHUB_CHECKS_MAX_OUTPUT_CHARS, GithubChecksClient, GithubChecksError,
    GithubIssueTarget, env_non_empty, parse_github_repository,
};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::num::{NonZeroU64, NonZeroUsize};

/// Deterministic hidden HTML marker embedded in Canon Clerk's sticky GitHub Issue advisory comments.
pub const GITHUB_ADVISORY_COMMENT_MARKER: &str = "<!-- canon-clerk-advisory -->";

/// Default maximum number of paginated comment pages scanned when searching for an existing sticky comment (`10` pages × `100` comments/page = `1,000` comments).
pub const DEFAULT_GITHUB_COMMENT_MAX_PAGES: usize = 10;

/// Environment variable supplying the GitHub web server origin (e.g., `https://github.com`) inside GitHub Actions.
pub const ENV_GITHUB_SERVER_URL: &str = "GITHUB_SERVER_URL";

/// Environment variable supplying the GitHub Actions workflow run identifier.
pub const ENV_GITHUB_RUN_ID: &str = "GITHUB_RUN_ID";

const GITHUB_ISSUE_COMMENTS_PER_PAGE: usize = 100;

const COMMENT_TRUNCATION_NOTICE: &str =
    "\n\n...(truncated to fit GitHub's 65,535-character Issue comment limit)";

/// Resolved GitHub Issue comment publication target, pagination bound, and optional Actions provenance link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubIssueCommentTarget {
    /// Target repository, issue number, API endpoint, and bearer token.
    pub issue: GithubIssueTarget,
    /// Positive maximum number of `Link: rel="next"` comment pages scanned when looking up an existing sticky comment.
    pub max_pages: NonZeroUsize,
    /// Optional GitHub Actions job log or workflow run URL rendered in the comment provenance footer.
    pub run_url: Option<String>,
}

/// Desired sticky-comment publication action derived from the `advise` outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IssueCommentAction {
    /// Create a new sticky comment or update the existing one in place with the full Markdown advisory body.
    Upsert(String),
    /// If an existing sticky comment is present, update it in place with a concise neutral cleared-advice note;
    /// if none exists, skip creation with zero `POST` requests.
    ClearIfPresent(String),
}

/// Terminal disposition reported after executing [`IssueCommentPublisher::publish_issue_comment`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueCommentOutcome {
    /// Created a new sticky comment via `POST /repos/{owner}/{repo}/issues/{number}/comments`.
    Created,
    /// Updated an existing sticky comment in place via `PATCH /repos/{owner}/{repo}/issues/comments/{id}`.
    Updated,
    /// Cleared an existing sticky comment in place via `PATCH /repos/{owner}/{repo}/issues/comments/{id}`.
    Cleared,
    /// No existing sticky comment was found during a [`IssueCommentAction::ClearIfPresent`] pass; skipped `POST`.
    SkippedNoExisting,
}

/// Metadata returned after executing GitHub Issue advisory comment publication.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishedIssueComment {
    /// Terminal publication outcome.
    pub outcome: IssueCommentOutcome,
    /// Numeric GitHub comment identifier when a comment was created, updated, or cleared.
    pub comment_id: Option<u64>,
    /// Optional web URL for the created/updated GitHub comment.
    pub html_url: Option<String>,
    /// Number of comment listing pages scanned via `GET /issues/{number}/comments`.
    pub pages_scanned: usize,
    /// Total number of GitHub REST API requests issued (`GET` pages plus optional `POST`/`PATCH`).
    pub requests_sent: usize,
    /// Whether the lookup hit `max_pages` while more pages remained without locating the sticky marker.
    pub hit_page_cap: bool,
}

/// Outbound port for idempotent, replaceable GitHub Issue advisory comment publication.
pub trait IssueCommentPublisher: Send + Sync {
    /// Scans for an existing sticky comment and executes `action` (`POST`, in-place `PATCH`, or skip).
    fn publish_issue_comment(
        &self,
        target: &GithubIssueCommentTarget,
        action: &IssueCommentAction,
    ) -> Result<PublishedIssueComment, GithubChecksError>;
}

#[derive(Deserialize)]
struct GithubIssueCommentRecord {
    id: u64,
    #[serde(default)]
    body: Option<String>,
}

#[derive(Serialize)]
struct IssueCommentBody<'a> {
    body: &'a str,
}

#[derive(Deserialize)]
struct IssueCommentWriteResponse {
    id: u64,
    #[serde(default)]
    html_url: Option<String>,
}

/// Resolves and validates the [`GithubIssueCommentTarget`] from explicit CLI overrides and environment
/// variables up front before any model spend occurs (`docs/architecture/github.md` §2 & §8).
///
/// # Parameter Fallbacks & Bounds
///
/// - `repo_flag`: Falls back to `GITHUB_REPOSITORY` in `env`.
/// - `issue_number_flag`: When `None`, falls back to `issue.number` in `GITHUB_EVENT_PATH`.
/// - `max_pages_flag`: When `None`, defaults to [`DEFAULT_GITHUB_COMMENT_MAX_PAGES`] (`10`).
/// - `check_run_id_flag`: Falls back to `CANON_CLERK_GITHUB_CHECK_RUN_ID` in `env`; when present alongside
///   `GITHUB_SERVER_URL` and `GITHUB_RUN_ID`, upgrades the provenance footer link to `/actions/runs/<run_id>/job/<check_run_id>`.
///
/// # Errors
///
/// Returns [`GithubChecksError::Config`] with an actionable `Hint:` when required credentials,
/// repository slug, issue number, or optional `check_run_id` are missing or malformed.
pub fn resolve_github_issue_comment_target(
    repo_flag: Option<&str>,
    issue_number_flag: Option<NonZeroU64>,
    max_pages_flag: Option<NonZeroUsize>,
    check_run_id_flag: Option<&str>,
    env: &BTreeMap<String, String>,
) -> Result<GithubIssueCommentTarget, GithubChecksError> {
    let token = env_non_empty(env, ENV_GITHUB_TOKEN)
        .or_else(|| env_non_empty(env, ENV_GH_TOKEN))
        .ok_or_else(|| {
            GithubChecksError::Config(
                "Missing GitHub authentication token for `--publish-github-issue-comment`.\n  \
                 Hint: Set `GITHUB_TOKEN` (or `GH_TOKEN`) with `issues: write` permission before running `canon-clerk advise`."
                    .to_string(),
            )
        })?;

    let raw_repo = repo_flag
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| env_non_empty(env, ENV_GITHUB_REPOSITORY))
        .ok_or_else(|| {
            GithubChecksError::Config(
                "Missing target GitHub repository for `--publish-github-issue-comment`.\n  \
                 Hint: Pass `--github-repo <owner/repo>` or set `GITHUB_REPOSITORY`."
                    .to_string(),
            )
        })?;
    let (owner, repo) = parse_github_repository(raw_repo)?;

    let issue_number = match issue_number_flag {
        Some(num) => num,
        None => {
            let inquiry = parse_issue_context_from_event_path(env).map_err(|err| match err {
                GithubChecksError::Config(msg) => GithubChecksError::Config(format!(
                    "Unable to resolve target issue number for `--publish-github-issue-comment`: {msg}"
                )),
                other => other,
            })?;
            NonZeroU64::new(inquiry.number).ok_or_else(|| {
                GithubChecksError::Config(
                    "GitHub event payload `issue.number` must be a positive integer (`>= 1`).\n  \
                     Hint: Pass an explicit issue number via `--github-issue <NUMBER>`."
                        .to_string(),
                )
            })?
        }
    };

    let check_run_id = resolve_check_run_id(check_run_id_flag, env)?;

    let max_pages = max_pages_flag.unwrap_or(
        const { NonZeroUsize::MIN.saturating_add(DEFAULT_GITHUB_COMMENT_MAX_PAGES - 1) },
    );

    let api_base_url = env_non_empty(env, ENV_GITHUB_API_URL)
        .unwrap_or(DEFAULT_GITHUB_API_URL)
        .trim_end_matches('/')
        .to_string();

    let run_url = resolve_actions_run_url(&owner, &repo, check_run_id, env);

    Ok(GithubIssueCommentTarget {
        issue: GithubIssueTarget {
            api_base_url,
            owner,
            repo,
            issue_number,
            token: token.to_string(),
        },
        max_pages,
        run_url,
    })
}

/// Resolves an optional GitHub Actions job-log or workflow-run URL from standard Actions env vars.
fn resolve_actions_run_url(
    owner: &str,
    repo: &str,
    check_run_id: Option<NonZeroU64>,
    env: &BTreeMap<String, String>,
) -> Option<String> {
    let server_url = env_non_empty(env, ENV_GITHUB_SERVER_URL)?.trim_end_matches('/');
    if (!server_url.starts_with("https://") && !server_url.starts_with("http://"))
        || server_url.chars().any(char::is_whitespace)
    {
        return None;
    }

    let run_id = env_non_empty(env, ENV_GITHUB_RUN_ID)?;
    if !run_id.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }

    match check_run_id {
        Some(job_id) => Some(format!(
            "{server_url}/{owner}/{repo}/actions/runs/{run_id}/job/{job_id}"
        )),
        None => Some(format!("{server_url}/{owner}/{repo}/actions/runs/{run_id}")),
    }
}

fn render_provenance_footer(run_url: Option<&str>) -> String {
    let Some(url) = run_url.map(str::trim).filter(|u| !u.is_empty()) else {
        return String::new();
    };
    let label = if url.contains("/job/") {
        "View job logs"
    } else {
        "View workflow run"
    };
    format!("\n\n---\n<sub>Updated by Canon Clerk · [{label}]({url})</sub>")
}

/// Formats an active advisory Markdown brief into a sticky GitHub Issue comment body,
/// prepending [`GITHUB_ADVISORY_COMMENT_MARKER`], appending the optional job/run provenance footer,
/// and enforcing GitHub's 65,535-character limit at valid Unicode scalar boundaries while preserving
/// both the sticky marker and the provenance footer.
pub fn format_advisory_issue_comment_body(markdown: &str, run_url: Option<&str>) -> String {
    format_bounded_sticky_comment(markdown.trim(), run_url, GITHUB_CHECKS_MAX_OUTPUT_CHARS)
}

/// Formats a concise neutral status note used to clear an existing sticky comment in place
/// after an edit shifts an issue into a short-circuit outcome, preserving both
/// [`GITHUB_ADVISORY_COMMENT_MARKER`] and the optional job/run provenance footer.
pub fn format_cleared_issue_comment_body(reason: &str, run_url: Option<&str>) -> String {
    let note = format!("_{}_", reason.trim());
    format_bounded_sticky_comment(&note, run_url, GITHUB_CHECKS_MAX_OUTPUT_CHARS)
}

fn format_bounded_sticky_comment(content: &str, run_url: Option<&str>, max_chars: usize) -> String {
    let prefix = format!("{GITHUB_ADVISORY_COMMENT_MARKER}\n\n");
    let footer = render_provenance_footer(run_url);
    let full = format!("{prefix}{content}{footer}");
    if full.chars().count() <= max_chars {
        return full;
    }

    let prefix_chars = prefix.chars().count();
    let footer_chars = footer.chars().count();
    let notice_chars = COMMENT_TRUNCATION_NOTICE.chars().count();

    if max_chars >= prefix_chars + notice_chars + footer_chars {
        let content_budget = max_chars - prefix_chars - notice_chars - footer_chars;
        let truncated_content: String = content.chars().take(content_budget).collect();
        return format!("{prefix}{truncated_content}{COMMENT_TRUNCATION_NOTICE}{footer}");
    }

    if max_chars >= prefix_chars + notice_chars {
        let content_budget = max_chars - prefix_chars - notice_chars;
        let truncated_content: String = content.chars().take(content_budget).collect();
        return format!("{prefix}{truncated_content}{COMMENT_TRUNCATION_NOTICE}");
    }

    full.chars().take(max_chars).collect()
}

struct StickyCommentScan {
    found_comment_id: Option<u64>,
    pages_scanned: usize,
    hit_page_cap: bool,
}

fn parse_issue_comments_page(
    body: &str,
) -> Result<Vec<GithubIssueCommentRecord>, GithubChecksError> {
    serde_json::from_str(body).map_err(|err| {
        GithubChecksError::Protocol(format!(
            "failed to decode GitHub Issue comments response: {err}\n  \
             Hint: Verify the GitHub API endpoint returned a valid JSON array of issue comments."
        ))
    })
}

fn find_sticky_comment_paginated<F>(
    target: &GithubIssueCommentTarget,
    mut fetch_page: F,
) -> Result<StickyCommentScan, GithubChecksError>
where
    F: FnMut(&str) -> Result<(u16, Option<String>, String), GithubChecksError>,
{
    let mut next_url = Some(format!(
        "{}/repos/{}/{}/issues/{}/comments?per_page={GITHUB_ISSUE_COMMENTS_PER_PAGE}",
        target.issue.api_base_url, target.issue.owner, target.issue.repo, target.issue.issue_number
    ));
    let max_pages = target.max_pages.get();
    let mut pages_scanned = 0usize;

    for page_idx in 1..=max_pages {
        let Some(url) = next_url.take() else {
            break;
        };
        pages_scanned = page_idx;

        let (status, link_header, body) = fetch_page(&url)?;
        if !(200..300).contains(&status) {
            return Err(GithubChecksError::Http {
                status,
                url,
                message: format!(
                    "{}\n  Hint: Verify `GITHUB_TOKEN` (or `GH_TOKEN`) has `issues: write` permission on `{}/{}`.",
                    extract_github_error_message(&body),
                    target.issue.owner,
                    target.issue.repo
                ),
            });
        }

        let comments = parse_issue_comments_page(&body)?;
        if let Some(matched) = comments.into_iter().find(|comment| {
            comment
                .body
                .as_deref()
                .is_some_and(|text| text.contains(GITHUB_ADVISORY_COMMENT_MARKER))
        }) {
            return Ok(StickyCommentScan {
                found_comment_id: Some(matched.id),
                pages_scanned,
                hit_page_cap: false,
            });
        }

        let following_url = link_header.as_deref().and_then(parse_next_link_header);
        if page_idx == max_pages && following_url.is_some() {
            eprintln!(
                "warning: reached `--github-comment-max-pages` ({max_pages}) while scanning issue #{} comments without finding `{GITHUB_ADVISORY_COMMENT_MARKER}`; stopping scan.",
                target.issue.issue_number
            );
            return Ok(StickyCommentScan {
                found_comment_id: None,
                pages_scanned,
                hit_page_cap: true,
            });
        }
        next_url = following_url;
    }

    Ok(StickyCommentScan {
        found_comment_id: None,
        pages_scanned,
        hit_page_cap: false,
    })
}

impl IssueCommentPublisher for GithubChecksClient {
    fn publish_issue_comment(
        &self,
        target: &GithubIssueCommentTarget,
        action: &IssueCommentAction,
    ) -> Result<PublishedIssueComment, GithubChecksError> {
        let scan = find_sticky_comment_paginated(target, |url| {
            self.send_get_with_link(url, &target.issue.token, GITHUB_API_ACCEPT)
        })?;

        let (method, write_url, raw_body, outcome) = match (scan.found_comment_id, action) {
            (Some(comment_id), IssueCommentAction::Upsert(markdown)) => (
                Method::PATCH,
                format!(
                    "{}/repos/{}/{}/issues/comments/{comment_id}",
                    target.issue.api_base_url, target.issue.owner, target.issue.repo
                ),
                format_advisory_issue_comment_body(markdown, target.run_url.as_deref()),
                IssueCommentOutcome::Updated,
            ),
            (None, IssueCommentAction::Upsert(markdown)) => (
                Method::POST,
                format!(
                    "{}/repos/{}/{}/issues/{}/comments",
                    target.issue.api_base_url,
                    target.issue.owner,
                    target.issue.repo,
                    target.issue.issue_number
                ),
                format_advisory_issue_comment_body(markdown, target.run_url.as_deref()),
                IssueCommentOutcome::Created,
            ),
            (Some(comment_id), IssueCommentAction::ClearIfPresent(reason)) => (
                Method::PATCH,
                format!(
                    "{}/repos/{}/{}/issues/comments/{comment_id}",
                    target.issue.api_base_url, target.issue.owner, target.issue.repo
                ),
                format_cleared_issue_comment_body(reason, target.run_url.as_deref()),
                IssueCommentOutcome::Cleared,
            ),
            (None, IssueCommentAction::ClearIfPresent(_)) => {
                return Ok(PublishedIssueComment {
                    outcome: IssueCommentOutcome::SkippedNoExisting,
                    comment_id: None,
                    html_url: None,
                    pages_scanned: scan.pages_scanned,
                    requests_sent: scan.pages_scanned,
                    hit_page_cap: scan.hit_page_cap,
                });
            }
        };

        let payload = IssueCommentBody { body: &raw_body };
        let (status, resp_body) =
            self.send_json(method, &write_url, &target.issue.token, &payload)?;
        if !(200..300).contains(&status) {
            return Err(GithubChecksError::Http {
                status,
                url: write_url,
                message: format!(
                    "{}\n  Hint: Verify `GITHUB_TOKEN` (or `GH_TOKEN`) has `issues: write` permission on `{}/{}`.",
                    extract_github_error_message(&resp_body),
                    target.issue.owner,
                    target.issue.repo
                ),
            });
        }

        let parsed: IssueCommentWriteResponse =
            serde_json::from_str(&resp_body).map_err(|err| {
                GithubChecksError::Protocol(format!(
                    "failed to decode GitHub Issue comment response: {err}"
                ))
            })?;

        Ok(PublishedIssueComment {
            outcome,
            comment_id: Some(parsed.id),
            html_url: parsed.html_url,
            pages_scanned: scan.pages_scanned,
            requests_sent: scan.pages_scanned + 1,
            hit_page_cap: scan.hit_page_cap,
        })
    }
}

#[cfg(test)]
#[path = "issue_comment_tests.rs"]
mod tests;
