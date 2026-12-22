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

//! GitHub Pull Request, Diff, Linked Issue, and Commit fetching implementation for [`GithubChecksClient`].

use super::client::{GITHUB_API_ACCEPT, GITHUB_API_DIFF_ACCEPT, extract_github_error_message};
use super::linked_issues::parse_github_issue_json;
use super::{
    ENV_CANON_CLERK_GITHUB_CHECK_RUN_ID, GithubChecksClient, GithubChecksError,
    GithubPullRequestFetcher, GithubPullRequestMetadata, GithubPullRequestTarget, env_non_empty,
};
use crate::caseload::{CommitMessageContext, LinkedIssueContext};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::num::NonZeroU64;

#[derive(Deserialize)]
struct PullRequestApiResponse {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    head: Option<PullRequestHeadRef>,
    #[serde(default)]
    labels: Vec<PullRequestLabelRef>,
}

#[derive(Deserialize)]
struct PullRequestHeadRef {
    #[serde(default)]
    sha: Option<String>,
}

#[derive(Deserialize)]
struct PullRequestLabelRef {
    #[serde(default)]
    name: Option<String>,
}

impl GithubPullRequestFetcher for GithubChecksClient {
    fn fetch_pull_request_metadata(
        &self,
        target: &GithubPullRequestTarget,
    ) -> Result<GithubPullRequestMetadata, GithubChecksError> {
        let url = format!(
            "{}/repos/{}/{}/pulls/{}",
            target.api_base_url, target.owner, target.repo, target.pull_number
        );
        let (status, _, body) = self.send_get_with_link(&url, &target.token, GITHUB_API_ACCEPT)?;
        if !(200..300).contains(&status) {
            return Err(GithubChecksError::Http {
                status,
                url,
                message: extract_github_error_message(&body),
            });
        }
        let parsed: PullRequestApiResponse = serde_json::from_str(&body).map_err(|err| {
            GithubChecksError::Protocol(format!(
                "failed to decode GitHub Pull Request metadata response: {err}"
            ))
        })?;
        Ok(GithubPullRequestMetadata {
            title: parsed
                .title
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            body: parsed.body.filter(|s| !s.trim().is_empty()),
            head_sha: parsed
                .head
                .and_then(|h| h.sha)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            labels: parsed
                .labels
                .into_iter()
                .filter_map(|label| {
                    label
                        .name
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                })
                .collect(),
            actor: None,
        })
    }

    fn fetch_pull_request_diff(
        &self,
        target: &GithubPullRequestTarget,
    ) -> Result<String, GithubChecksError> {
        let url = format!(
            "{}/repos/{}/{}/pulls/{}",
            target.api_base_url, target.owner, target.repo, target.pull_number
        );
        let (status, _, body) =
            self.send_get_with_link(&url, &target.token, GITHUB_API_DIFF_ACCEPT)?;
        if !(200..300).contains(&status) {
            return Err(GithubChecksError::Http {
                status,
                url,
                message: extract_github_error_message(&body),
            });
        }
        Ok(body)
    }

    fn fetch_issue(
        &self,
        target: &GithubPullRequestTarget,
        issue_number: u64,
    ) -> Result<Option<LinkedIssueContext>, GithubChecksError> {
        let url = format!(
            "{}/repos/{}/{}/issues/{}",
            target.api_base_url, target.owner, target.repo, issue_number
        );
        let (status, _, body) = self.send_get_with_link(&url, &target.token, GITHUB_API_ACCEPT)?;
        if status == 404 || status == 403 {
            return Ok(None);
        }
        if !(200..300).contains(&status) {
            return Err(GithubChecksError::Http {
                status,
                url,
                message: extract_github_error_message(&body),
            });
        }
        parse_github_issue_json(&body)
    }

    fn fetch_pull_request_commits(
        &self,
        target: &GithubPullRequestTarget,
    ) -> Result<Vec<CommitMessageContext>, GithubChecksError> {
        super::commits::fetch_pr_commits_paginated(target, |url| {
            self.send_get_with_link(url, &target.token, GITHUB_API_ACCEPT)
        })
    }
}

pub(super) fn resolve_check_run_id(
    check_run_id_flag: Option<&str>,
    env: &BTreeMap<String, String>,
) -> Result<Option<NonZeroU64>, GithubChecksError> {
    if let Some(raw) = check_run_id_flag {
        return parse_github_check_run_id(raw, "`--github-check-run-id`").map(Some);
    }

    let Some(raw) = env_non_empty(env, ENV_CANON_CLERK_GITHUB_CHECK_RUN_ID) else {
        return Ok(None);
    };
    parse_github_check_run_id(raw, "`CANON_CLERK_GITHUB_CHECK_RUN_ID`").map(Some)
}

fn parse_github_check_run_id(raw: &str, source: &str) -> Result<NonZeroU64, GithubChecksError> {
    let trimmed = raw.trim();
    trimmed.parse::<NonZeroU64>().map_err(|_| {
        GithubChecksError::Config(format!(
            "Invalid GitHub Check Run ID `{trimmed}` for {source}: expected a positive integer (>= 1).\n  \
             Hint: Pass `--github-check-run-id <ID>` (e.g., `${{{{ job.check_run_id }}}}` in GitHub Actions) or omit the flag to create a new Check Run."
        ))
    })
}
