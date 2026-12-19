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

//! GitHub Checks API report construction and publication adapter for `canon-clerk audit`.

use super::AuditArgs;
use super::render::collapse_whitespace;
use crate::caseload::{Caseload, CaseloadVerdict, CodeAnnotation, VerdictStatus};
use crate::cli::CliError;
use crate::github::{
    CheckRunConclusion, CheckRunPublisher, CheckRunReport, GITHUB_CHECKS_MAX_OUTPUT_CHARS,
    GithubBypassMatch, GithubCheckTarget, GithubChecksClient, extract_pr_head_sha_from_event_json,
};
use crate::report::{
    MarkdownRenderOptions, MarkdownRepoContext, build_report_model, render_check_run_markdown,
    render_markdown_with_options,
};
use crate::telemetry::TelemetryEvent;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OwnedMarkdownRepoContext {
    pub server_url: String,
    pub repository: String,
    pub base_ref: String,
    pub head_sha: Option<String>,
}

impl OwnedMarkdownRepoContext {
    pub(super) fn as_ref(&self) -> MarkdownRepoContext<'_> {
        MarkdownRepoContext {
            server_url: &self.server_url,
            repository: &self.repository,
            base_ref: &self.base_ref,
            head_sha: self.head_sha.as_deref(),
        }
    }
}

pub(super) fn resolve_markdown_repo_context(
    args: &AuditArgs,
    github_target: Option<&GithubCheckTarget>,
    env: &BTreeMap<String, String>,
) -> Option<OwnedMarkdownRepoContext> {
    let env_non_empty = |key: &str| {
        env.get(key)
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    };

    let repository = github_target
        .map(|t| format!("{}/{}", t.owner, t.repo))
        .or_else(|| env_non_empty("GITHUB_REPOSITORY"))?;
    let server_url =
        env_non_empty("GITHUB_SERVER_URL").unwrap_or_else(|| "https://github.com".to_string());
    let base_ref = env_non_empty("GITHUB_BASE_REF").unwrap_or_else(|| "main".to_string());

    let head_sha = github_target
        .map(|t| t.head_sha.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            args.github_check
                .github_head_sha
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .or_else(|| {
            let event_path = env_non_empty("GITHUB_EVENT_PATH")?;
            let contents = fs::read_to_string(Path::new(&event_path)).ok()?;
            extract_pr_head_sha_from_event_json(&contents)
        })
        .or_else(|| {
            let is_pr_target = env
                .get("GITHUB_EVENT_NAME")
                .map(|v| v.trim())
                .is_some_and(|v| v == "pull_request_target");
            if is_pr_target {
                None
            } else {
                env_non_empty("GITHUB_SHA")
            }
        });

    Some(OwnedMarkdownRepoContext {
        server_url,
        repository,
        base_ref,
        head_sha,
    })
}

pub(super) fn append_github_step_summary(
    summary_path: &Path,
    caseload: &Caseload,
    telemetry_events: Option<&[TelemetryEvent]>,
    report_url: Option<&str>,
    repo_context: Option<MarkdownRepoContext<'_>>,
) -> std::io::Result<()> {
    if let Some(parent) = summary_path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = fs::create_dir_all(parent);
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(summary_path)?;

    write_github_markdown_summary(
        caseload,
        telemetry_events,
        report_url,
        repo_context,
        &mut file,
    )
}

pub(super) fn write_github_markdown_summary(
    caseload: &Caseload,
    telemetry_events: Option<&[TelemetryEvent]>,
    report_url: Option<&str>,
    repo_context: Option<MarkdownRepoContext<'_>>,
    out: &mut dyn Write,
) -> std::io::Result<()> {
    let model = build_report_model(caseload, telemetry_events);
    let mut rendered = render_markdown_with_options(
        &model,
        &MarkdownRenderOptions {
            report_url,
            repo_context,
            max_chars: Some(GITHUB_CHECKS_MAX_OUTPUT_CHARS),
        },
    );
    if caseload.verdict.is_none()
        && let (_, Some(validation_md)) = collect_validation_findings(caseload)
    {
        let remaining = GITHUB_CHECKS_MAX_OUTPUT_CHARS.saturating_sub(rendered.chars().count());
        if remaining > 0 {
            if validation_md.chars().count() <= remaining {
                rendered.push_str(&validation_md);
            } else {
                let prefix: String = validation_md.chars().take(remaining).collect();
                rendered.push_str(&prefix);
            }
        }
    }
    out.write_all(rendered.as_bytes())
}

pub(super) fn publish_github_check_if_enabled(
    args: &AuditArgs,
    caseload: &Caseload,
    telemetry_events: Option<&[TelemetryEvent]>,
    github_target: Option<&GithubCheckTarget>,
    report_url: Option<&str>,
    env: &BTreeMap<String, String>,
) -> Result<(), CliError> {
    let Some(target) = github_target else {
        return Ok(());
    };
    let repo_ctx = resolve_markdown_repo_context(args, Some(target), env);
    let report = build_audit_check_run_report(
        args.github_check.resolved_check_name(),
        caseload,
        telemetry_events,
        report_url,
        repo_ctx.as_ref().map(OwnedMarkdownRepoContext::as_ref),
    );
    publish_check_run_report(args, target, &report)
}

pub(super) fn publish_skipped_github_check_if_enabled(
    args: &AuditArgs,
    missing_provider_slug: &str,
    github_target: Option<&GithubCheckTarget>,
) -> Result<(), CliError> {
    let Some(target) = github_target else {
        return Ok(());
    };
    let check_name = args.github_check.resolved_check_name();
    let summary = format_missing_credentials_skip_markdown(missing_provider_slug);
    let report = CheckRunReport {
        name: check_name.clone(),
        conclusion: CheckRunConclusion::Skipped,
        title: format!("{check_name}: SKIPPED"),
        summary,
        text: None,
        annotations: Vec::new(),
    };
    publish_check_run_report(args, target, &report)
}

pub(super) fn format_missing_credentials_skip_markdown(missing_provider_slug: &str) -> String {
    format!(
        "### Canon Clerk Audit Gate: SKIPPED\n\nLive audit skipped because provider API credentials for `{missing_provider_slug}` are unavailable in this execution context (`--on-missing-credentials skip`). Deterministic static canon validation passed prior to skip.\n"
    )
}

pub(super) fn publish_bypassed_github_check_if_enabled(
    args: &AuditArgs,
    bypass: &GithubBypassMatch,
    github_target: Option<&GithubCheckTarget>,
) -> Result<(), CliError> {
    let Some(target) = github_target else {
        return Ok(());
    };
    let check_name = args.github_check.resolved_check_name();
    let summary = format_bypass_label_skip_markdown(bypass);
    let report = CheckRunReport {
        name: check_name.clone(),
        conclusion: CheckRunConclusion::Skipped,
        title: format!(
            "{check_name}: SKIPPED (bypassed via label '{}')",
            bypass.label
        ),
        summary,
        text: None,
        annotations: Vec::new(),
    };
    publish_check_run_report(args, target, &report)
}

pub(super) fn format_bypass_label_skip_markdown(bypass: &GithubBypassMatch) -> String {
    let actor_clause = bypass
        .actor
        .as_deref()
        .map(|actor| format!(" (triggered by `@{actor}`)"))
        .unwrap_or_default();
    format!(
        "### Canon Clerk Audit Gate: SKIPPED (Bypassed via `{}`)\n\n\
         Audit evaluation was bypassed before model spend (0 tokens, 0 model calls) because the pull request carries the configured bypass label `{}`{actor_clause}.\n\n\
         Remove the `{}` label to re-run Canon Clerk Audit.\n",
        bypass.label, bypass.label, bypass.label
    )
}

fn publish_check_run_report(
    args: &AuditArgs,
    target: &GithubCheckTarget,
    report: &CheckRunReport,
) -> Result<(), CliError> {
    let client = GithubChecksClient::new();
    client.publish_check_run(target, report).map_err(|err| {
        let replay_path = args
            .io
            .output_caseload
            .as_deref()
            .and_then(|p| p.to_str())
            .unwrap_or("caseload.json");
        CliError::usage(format!(
            "Failed to publish GitHub Check Run `{}` to {}/{}: {err}\n  \
             Hint: Verify `GITHUB_TOKEN` / `GH_TOKEN` has `checks: write` permission and replay without LLM spend via `canon-clerk audit --caseload {replay_path} --publish-github-check`.",
            report.name, target.owner, target.repo
        ))
    })?;
    Ok(())
}

pub(super) fn build_audit_check_run_report(
    check_name: String,
    caseload: &Caseload,
    telemetry_events: Option<&[TelemetryEvent]>,
    report_url: Option<&str>,
    repo_context: Option<MarkdownRepoContext<'_>>,
) -> CheckRunReport {
    let model = build_report_model(caseload, telemetry_events);
    let md = render_check_run_markdown(
        &model,
        &MarkdownRenderOptions {
            report_url,
            repo_context,
            max_chars: Some(GITHUB_CHECKS_MAX_OUTPUT_CHARS),
        },
    );

    if let Some(verdict) = &caseload.verdict {
        let conclusion = if verdict.status == VerdictStatus::Fail {
            CheckRunConclusion::Failure
        } else {
            CheckRunConclusion::Success
        };
        let badge = if verdict.is_pass() { "PASS" } else { "FAIL" };
        let title = format!("{check_name}: {badge} ({})", verdict.summary);
        let annotations = collect_verdict_annotations(verdict);
        return CheckRunReport {
            name: check_name,
            conclusion,
            title,
            summary: md.summary,
            text: md.text,
            annotations,
        };
    }

    let (annotations, text) = collect_validation_findings(caseload);
    let title = format!("{check_name}: FAIL (Candidate canon static validation failed)");
    CheckRunReport {
        name: check_name,
        conclusion: CheckRunConclusion::Failure,
        title,
        summary: md.summary,
        text,
        annotations,
    }
}

fn collect_verdict_annotations(verdict: &CaseloadVerdict) -> Vec<CodeAnnotation> {
    let mut annotations = Vec::new();
    for adj in &verdict.adjudications {
        for ann in &adj.annotations {
            let mut enriched = ann.clone();
            if enriched
                .title
                .as_deref()
                .is_none_or(|t| t.trim().is_empty())
            {
                enriched.title = Some(adj.canon_path.clone());
            }
            annotations.push(enriched);
        }
    }
    annotations
}

pub(super) fn collect_validation_findings(
    caseload: &Caseload,
) -> (Vec<CodeAnnotation>, Option<String>) {
    let mut annotations = Vec::new();
    let mut text = String::new();

    if let Some(validation) = &caseload.validation {
        for (canon_id, meta) in &validation.results {
            for diag in &meta.diagnostics {
                let mut enriched = diag.clone();
                if enriched
                    .title
                    .as_deref()
                    .is_none_or(|t| t.trim().is_empty())
                {
                    enriched.title = Some(canon_id.clone());
                }
                let _ = writeln!(
                    text,
                    "- **`{canon_id}`** (`{}:{}` · `{}`): {}",
                    enriched.path,
                    enriched.start_line,
                    enriched.annotation_level.as_str(),
                    collapse_whitespace(&enriched.message)
                );
                annotations.push(enriched);
            }
        }
    }

    let text_opt = if text.is_empty() {
        None
    } else {
        Some(format!("### Static Validation Diagnostics\n\n{text}"))
    };
    (annotations, text_opt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_markdown_repo_context_guards_pull_request_target_head_sha() {
        let args = AuditArgs::default();
        let mut env = BTreeMap::new();
        env.insert(
            "GITHUB_SERVER_URL".to_string(),
            "https://github.com".to_string(),
        );
        env.insert(
            "GITHUB_REPOSITORY".to_string(),
            "PAIR-code/canon-clerk".to_string(),
        );
        env.insert("GITHUB_BASE_REF".to_string(), "main".to_string());
        env.insert(
            "GITHUB_EVENT_NAME".to_string(),
            "pull_request_target".to_string(),
        );
        env.insert("GITHUB_SHA".to_string(), "base-main-sha".to_string());

        let ctx = resolve_markdown_repo_context(&args, None, &env).expect("repo context");
        assert_eq!(ctx.repository, "PAIR-code/canon-clerk");
        assert_eq!(ctx.base_ref, "main");
        assert_eq!(ctx.head_sha, None);

        let dir = tempfile::tempdir().expect("tempdir");
        let event_path = dir.path().join("event.json");
        fs::write(
            &event_path,
            r#"{"pull_request":{"head":{"sha":"pr-head-456"}}}"#,
        )
        .expect("write event");
        env.insert(
            "GITHUB_EVENT_PATH".to_string(),
            event_path.display().to_string(),
        );
        let pr_ctx = resolve_markdown_repo_context(&args, None, &env).expect("repo context");
        assert_eq!(pr_ctx.head_sha.as_deref(), Some("pr-head-456"));

        env.remove("GITHUB_EVENT_PATH");
        env.insert("GITHUB_EVENT_NAME".to_string(), "push".to_string());
        let push_ctx = resolve_markdown_repo_context(&args, None, &env).expect("repo context");
        assert_eq!(push_ctx.head_sha.as_deref(), Some("base-main-sha"));
    }
}
