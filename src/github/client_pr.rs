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
    GithubChecksClient, GithubChecksError, GithubPullRequestFetcher, GithubPullRequestMetadata,
    GithubPullRequestTarget,
};
use crate::caseload::{CommitMessageContext, LinkedIssueContext};
use serde::Deserialize;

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
