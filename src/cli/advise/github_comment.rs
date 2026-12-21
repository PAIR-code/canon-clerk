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

//! GitHub Issue advisory comment publication adapter for `canon-clerk advise` (`docs/architecture/github.md` §8).

use super::render::render_markdown_output;
use crate::caseload::{Caseload, ScreeningOutcome};
use crate::cli::CliError;
use crate::github::{
    GithubChecksClient, GithubIssueCommentTarget, GithubIssueCommentTargetInputs,
    IssueCommentAction, IssueCommentPublisher, resolve_github_issue_comment_target,
};
use clap::Args;
use std::collections::BTreeMap;
use std::num::{NonZeroU64, NonZeroUsize};
use std::path::Path;

/// Composable CLI argument group for opt-in GitHub Issue sticky-comment publication on `canon-clerk advise`.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct GithubIssueCommentArgs {
    /// Publish or update a replaceable sticky GitHub Issue advisory comment when set (disabled by default; strictly opt-in CLI flag requiring `GITHUB_TOKEN`/`GH_TOKEN` with `issues: write`).
    #[arg(
        long = "publish-github-issue-comment",
        help_heading = "GitHub Publication",
        help = "Publish or update a replaceable sticky GitHub Issue advisory comment (requires GITHUB_TOKEN/GH_TOKEN with issues: write)"
    )]
    pub publish_github_issue_comment: bool,

    /// Optional maximum paginated comment pages scanned when searching for an existing sticky comment (`>= 1`; when `None`, falls back to `CANON_CLERK_GITHUB_COMMENT_MAX_PAGES`, then the default bound).
    #[arg(
        long = "github-comment-max-pages",
        value_name = "COUNT",
        help_heading = "GitHub Publication",
        help = "Maximum paginated comment pages scanned for an existing sticky comment (fallback env: CANON_CLERK_GITHUB_COMMENT_MAX_PAGES)"
    )]
    pub github_comment_max_pages: Option<NonZeroUsize>,

    /// Optional GitHub Actions job Check Run ID (`>= 1`, e.g., `${{ job.check_run_id }}`); when `None`, falls back to `CANON_CLERK_GITHUB_CHECK_RUN_ID`, and when both are omitted, the provenance footer links to the workflow run instead of the specific job.
    #[arg(
        long = "github-check-run-id",
        value_name = "ID",
        help_heading = "GitHub Publication",
        help = "Optional GitHub Actions job Check Run ID for direct job-log footer links (fallback env: CANON_CLERK_GITHUB_CHECK_RUN_ID)"
    )]
    pub github_check_run_id: Option<String>,
}

/// Resolves and validates the optional [`GithubIssueCommentTarget`] up front before any model spend occurs.
///
/// Returns `Ok(None)` when `comment_args.publish_github_issue_comment` is `false`.
///
/// # Errors
///
/// Returns a usage [`CliError`] (exit code `2`) when `--publish-github-issue-comment` is enabled
/// and required credentials, repository, issue number, page cap, or Check Run ID are missing or invalid.
pub(super) fn resolve_advise_comment_target(
    comment_args: &GithubIssueCommentArgs,
    repo_flag: Option<&str>,
    issue_number: Option<NonZeroU64>,
    env: &BTreeMap<String, String>,
) -> Result<Option<GithubIssueCommentTarget>, CliError> {
    if !comment_args.publish_github_issue_comment {
        return Ok(None);
    }

    let inputs = GithubIssueCommentTargetInputs {
        repo_flag,
        issue_number_flag: issue_number,
        max_pages_flag: comment_args.github_comment_max_pages,
        check_run_id_flag: comment_args.github_check_run_id.as_deref(),
    };
    let target = resolve_github_issue_comment_target(inputs, env)
        .map_err(|err| CliError::usage(err.to_string()))?;

    Ok(Some(target))
}

/// Translates a terminal `advise` [`Caseload`] into a sticky-comment publication action.
///
/// Returns `Ok(None)` when publication must be skipped completely (candidate canon validation
/// failure or upstream `screen` `adversarial` halt).
///
/// # Errors
///
/// Returns a runtime [`CliError`] (exit code `1`) if rendering the advisory Markdown fails.
pub(super) fn build_issue_comment_action(
    caseload: &Caseload,
) -> Result<Option<IssueCommentAction>, CliError> {
    if caseload.validation.as_ref().is_some_and(|v| v.has_errors) {
        return Ok(None);
    }

    if let Some(screening) = caseload.screening.as_ref() {
        match screening.outcome {
            ScreeningOutcome::Adversarial => return Ok(None),
            ScreeningOutcome::OutOfScope | ScreeningOutcome::NonActionable => {
                return Ok(Some(IssueCommentAction::ClearIfPresent(format!(
                    "Prior Canon Clerk advisory cleared: issue screened as `{}`.",
                    screening.outcome.as_str()
                ))));
            }
            ScreeningOutcome::Eligible => {}
        }
    }

    if caseload
        .discovery
        .as_ref()
        .is_some_and(|d| d.candidate_canons.is_empty())
    {
        return Ok(Some(IssueCommentAction::ClearIfPresent(
            "Prior Canon Clerk advisory cleared: no candidate canons matched this issue."
                .to_string(),
        )));
    }

    let Some(advisory) = caseload.advisory.as_ref() else {
        return Ok(Some(IssueCommentAction::ClearIfPresent(
            "Prior Canon Clerk advisory cleared: no advisory brief was produced for this issue."
                .to_string(),
        )));
    };

    if advisory.is_empty_applicable() {
        return Ok(Some(IssueCommentAction::ClearIfPresent(
            "Prior Canon Clerk advisory cleared: no governing canons currently apply to this issue."
                .to_string(),
        )));
    }

    if advisory.risks.is_empty() && advisory.omissions.is_empty() && advisory.guidance.is_empty() {
        return Ok(Some(IssueCommentAction::ClearIfPresent(
            "Prior Canon Clerk advisory cleared: no salient canons currently apply to this issue (all applicable canons are routine ambient baseline)."
                .to_string(),
        )));
    }

    let mut markdown_bytes = Vec::new();
    render_markdown_output(caseload, &mut markdown_bytes).map_err(|err| {
        CliError::runtime(format!(
            "Failed to render Markdown advisory for GitHub Issue comment: {err}"
        ))
    })?;
    let markdown = String::from_utf8(markdown_bytes).map_err(|err| {
        CliError::runtime(format!(
            "Rendered Markdown advisory was not valid UTF-8: {err}"
        ))
    })?;
    Ok(Some(IssueCommentAction::Upsert(markdown)))
}

/// Publishes or clears the sticky GitHub Issue advisory comment when `target` is `Some`.
///
/// Does nothing and returns `Ok(())` when `target` is `None`. When `output_caseload` is `None`,
/// error replay hints default to `advise-caseload.json`.
///
/// # Errors
///
/// Returns a runtime [`CliError`] (exit code `1`) if Markdown rendering fails, or a usage
/// [`CliError`] (exit code `2`) with an actionable replay hint if the GitHub API request fails.
pub(super) fn publish_github_issue_comment_if_enabled(
    output_caseload: Option<&Path>,
    caseload: &Caseload,
    target: Option<&GithubIssueCommentTarget>,
) -> Result<(), CliError> {
    let Some(target) = target else {
        return Ok(());
    };
    let Some(action) = build_issue_comment_action(caseload)? else {
        return Ok(());
    };

    let client = GithubChecksClient::new();
    client.publish_issue_comment(target, &action).map_err(|err| {
        let replay_path = output_caseload
            .and_then(|p| p.to_str())
            .unwrap_or("advise-caseload.json");
        CliError::usage(format!(
            "Failed to publish GitHub Issue advisory comment to {}/{}#{}: {err}\n  \
             Hint: Verify `GITHUB_TOKEN` / `GH_TOKEN` has `issues: write` permission and replay without LLM spend via `canon-clerk advise --caseload {replay_path} --github-issue {} --publish-github-issue-comment`.",
            target.issue.owner,
            target.issue.repo,
            target.issue.issue_number,
            target.issue.issue_number
        ))
    })?;
    Ok(())
}

#[cfg(test)]
#[path = "github_comment_tests.rs"]
mod tests;
