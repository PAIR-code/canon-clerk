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
use reqwest::{Method, Url};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::num::{NonZeroU64, NonZeroUsize};

/// Deterministic hidden HTML marker embedded in Canon Clerk's sticky GitHub Issue advisory comments.
pub const GITHUB_ADVISORY_COMMENT_MARKER: &str = "<!-- canon-clerk-advisory -->";

/// Default maximum number of paginated comment pages scanned when searching for an existing sticky comment.
pub const DEFAULT_GITHUB_COMMENT_MAX_PAGES: usize = 10;

/// Environment variable supplying a fallback maximum comment lookup page count when `--github-comment-max-pages` is omitted.
pub const ENV_CANON_CLERK_GITHUB_COMMENT_MAX_PAGES: &str = "CANON_CLERK_GITHUB_COMMENT_MAX_PAGES";

/// Environment variable supplying the GitHub web server origin inside GitHub Actions.
pub const ENV_GITHUB_SERVER_URL: &str = "GITHUB_SERVER_URL";

/// Environment variable supplying the GitHub Actions workflow run identifier.
pub const ENV_GITHUB_RUN_ID: &str = "GITHUB_RUN_ID";

const GITHUB_ISSUE_COMMENTS_PER_PAGE: usize = 100;

const COMMENT_TRUNCATION_NOTICE: &str =
    "\n\n...(truncated to fit GitHub's 65,535-character Issue comment limit)";

/// Explicit CLI overrides forwarded into [`resolve_github_issue_comment_target`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GithubIssueCommentTargetInputs<'a> {
    /// Optional `<owner>/<repo>` override; falls back to `GITHUB_REPOSITORY` when `None` or blank.
    pub repo_flag: Option<&'a str>,
    /// Optional positive issue number override; falls back to `issue.number` in `GITHUB_EVENT_PATH` when `None`.
    pub issue_number_flag: Option<NonZeroU64>,
    /// Optional maximum comment lookup page count; falls back to `CANON_CLERK_GITHUB_COMMENT_MAX_PAGES`, then [`DEFAULT_GITHUB_COMMENT_MAX_PAGES`], when `None`.
    pub max_pages_flag: Option<NonZeroUsize>,
    /// Optional GitHub Actions job Check Run ID override; falls back to `CANON_CLERK_GITHUB_CHECK_RUN_ID` when `None`.
    pub check_run_id_flag: Option<&'a str>,
}

/// Resolved GitHub Issue comment publication target, pagination bound, and optional Actions provenance link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubIssueCommentTarget {
    /// Target repository, issue number, API endpoint, and bearer token.
    pub issue: GithubIssueTarget,
    /// Positive maximum number of paginated comment pages scanned when looking up an existing sticky comment.
    pub max_pages: NonZeroUsize,
    /// Optional GitHub Actions job log or workflow run URL rendered in the comment provenance footer; omitted when `None`.
    pub run_url: Option<Url>,
}

/// Desired sticky-comment publication action derived from the `advise` outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IssueCommentAction {
    /// Create a new sticky comment or update the existing one in place with the advisory Markdown body.
    Upsert(String),
    /// Update an existing sticky comment in place with a neutral cleared-advice note, or skip creation if none exists.
    ClearIfPresent(String),
}

/// Terminal disposition reported after executing [`IssueCommentPublisher::publish_issue_comment`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueCommentOutcome {
    /// Created a new sticky comment on the target issue.
    Created,
    /// Updated an existing sticky comment in place with refreshed advisory content.
    Updated,
    /// Cleared an existing sticky comment in place with a neutral status note.
    Cleared,
    /// Skipped creation because no existing sticky comment was present during a clear pass.
    SkippedNoExisting,
}

/// Metadata returned after executing GitHub Issue advisory comment publication.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishedIssueComment {
    /// Terminal publication outcome.
    pub outcome: IssueCommentOutcome,
    /// Numeric GitHub comment identifier when a comment was created, updated, or cleared (`None` when skipped).
    pub comment_id: Option<u64>,
    /// Optional web URL for the created or updated GitHub comment (`None` when skipped or omitted by the server).
    pub html_url: Option<Url>,
    /// Number of comment listing pages scanned during sticky-marker lookup.
    pub pages_scanned: usize,
    /// Total number of GitHub REST API requests issued for this publication.
    pub requests_sent: usize,
    /// Whether lookup terminated at `max_pages` while additional pages remained without finding the sticky marker.
    pub hit_page_cap: bool,
}

/// Outbound port for idempotent, replaceable GitHub Issue advisory comment publication.
pub trait IssueCommentPublisher: Send + Sync {
    /// Locates any existing sticky comment on `target` and executes `action`.
    ///
    /// # Errors
    ///
    /// Returns [`GithubChecksError::Http`] on non-2xx GitHub API responses,
    /// [`GithubChecksError::Transport`] on network or timeout failures, and
    /// [`GithubChecksError::Protocol`] when a response payload cannot be decoded.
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
/// # Errors
///
/// Returns [`GithubChecksError::Config`] with an actionable `Hint:` when required credentials,
/// repository slug, issue number, `max_pages`, or optional `check_run_id` are missing or malformed.
pub fn resolve_github_issue_comment_target(
    inputs: GithubIssueCommentTargetInputs<'_>,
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

    let raw_repo = inputs
        .repo_flag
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

    let issue_number = match inputs.issue_number_flag {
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

    let check_run_id = resolve_check_run_id(inputs.check_run_id_flag, env)?;
    let max_pages = resolve_comment_max_pages(inputs.max_pages_flag, env)?;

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

fn resolve_comment_max_pages(
    max_pages_flag: Option<NonZeroUsize>,
    env: &BTreeMap<String, String>,
) -> Result<NonZeroUsize, GithubChecksError> {
    if let Some(pages) = max_pages_flag {
        return Ok(pages);
    }
    if let Some(raw) = env_non_empty(env, ENV_CANON_CLERK_GITHUB_COMMENT_MAX_PAGES) {
        return raw.parse::<NonZeroUsize>().map_err(|_| {
            GithubChecksError::Config(format!(
                "Invalid `{ENV_CANON_CLERK_GITHUB_COMMENT_MAX_PAGES}` value `{raw}`: expected a positive integer (>= 1).\n  \
                 Hint: Set `{ENV_CANON_CLERK_GITHUB_COMMENT_MAX_PAGES}` or `--github-comment-max-pages <COUNT>` to an integer >= 1."
            ))
        });
    }
    Ok(const { NonZeroUsize::MIN.saturating_add(DEFAULT_GITHUB_COMMENT_MAX_PAGES - 1) })
}

/// Resolves an optional GitHub Actions job-log or workflow-run URL from standard Actions env vars.
fn resolve_actions_run_url(
    owner: &str,
    repo: &str,
    check_run_id: Option<NonZeroU64>,
    env: &BTreeMap<String, String>,
) -> Option<Url> {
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

    let raw = match check_run_id {
        Some(job_id) => format!("{server_url}/{owner}/{repo}/actions/runs/{run_id}/job/{job_id}"),
        None => format!("{server_url}/{owner}/{repo}/actions/runs/{run_id}"),
    };
    Url::parse(&raw).ok()
}

fn render_provenance_footer(run_url: Option<&Url>) -> String {
    let Some(url) = run_url else {
        return String::new();
    };
    let label = if url.path().contains("/job/") {
        "View job logs"
    } else {
        "View workflow run"
    };
    format!("\n\n---\n<sub>Updated by Canon Clerk · [{label}]({url})</sub>")
}

/// Formats an active advisory Markdown brief into a sticky GitHub Issue comment body,
/// prepending [`GITHUB_ADVISORY_COMMENT_MARKER`], appending the optional provenance footer
/// (omitted when `run_url` is `None`), and enforcing GitHub's 65,535-character limit at valid
/// Unicode scalar boundaries while preserving both the sticky marker and the provenance footer.
pub fn format_advisory_issue_comment_body(markdown: &str, run_url: Option<&Url>) -> String {
    format_bounded_sticky_comment(markdown.trim(), run_url, GITHUB_CHECKS_MAX_OUTPUT_CHARS)
}

/// Formats a concise neutral status note used to clear an existing sticky comment in place,
/// preserving [`GITHUB_ADVISORY_COMMENT_MARKER`] and the optional provenance footer
/// (omitted when `run_url` is `None`).
pub fn format_cleared_issue_comment_body(reason: &str, run_url: Option<&Url>) -> String {
    let note = format!("_{}_", reason.trim());
    format_bounded_sticky_comment(&note, run_url, GITHUB_CHECKS_MAX_OUTPUT_CHARS)
}

fn format_bounded_sticky_comment(content: &str, run_url: Option<&Url>, max_chars: usize) -> String {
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
                format_advisory_issue_comment_body(markdown, target.run_url.as_ref()),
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
                format_advisory_issue_comment_body(markdown, target.run_url.as_ref()),
                IssueCommentOutcome::Created,
            ),
            (Some(comment_id), IssueCommentAction::ClearIfPresent(reason)) => (
                Method::PATCH,
                format!(
                    "{}/repos/{}/{}/issues/comments/{comment_id}",
                    target.issue.api_base_url, target.issue.owner, target.issue.repo
                ),
                format_cleared_issue_comment_body(reason, target.run_url.as_ref()),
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
            html_url: parsed.html_url.and_then(|u| Url::parse(&u).ok()),
            pages_scanned: scan.pages_scanned,
            requests_sent: scan.pages_scanned + 1,
            hit_page_cap: scan.hit_page_cap,
        })
    }
}

#[cfg(test)]
#[path = "issue_comment_tests.rs"]
mod tests;
