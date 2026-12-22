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

//! GitHub Flavored Markdown + Mermaid renderer for `canon-clerk report --format markdown`,
//! GitHub Check Runs (`--publish-github-check`), and `$GITHUB_STEP_SUMMARY`.

use super::markdown_links::canon_source_url;
use super::markdown_sections::{
    write_burst_tpm_mermaid, write_docket_table, write_failing_canons_callout, write_header,
    write_latency_mermaid, write_sieve_mermaid, write_single_trial_record,
    write_token_volume_mermaid,
};
use super::model::{CanonFate, CanonLifecycle, ReportModel};
use reqwest::Url;
use std::fmt::Write as _;

/// Optional repository link context for outlinking workspace-local canons and
/// deep-linking `CodeAnnotation` findings to PR head commit lines in Markdown reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkdownRepoContext {
    /// GitHub web host origin (e.g., `https://github.com`).
    pub server_url: Url,
    /// Repository slug in `<owner>/<repo>` form (e.g., `PAIR-code/canon-clerk`).
    pub repository: String,
    /// Target base branch or ref for workspace-local canon links (e.g., `main`).
    pub base_ref: String,
    /// Optional PR head commit SHA for `CodeAnnotation` file/line deep links.
    /// When `None` (or blank), `CodeAnnotation` headers fall back to plain unlinked
    /// `path:L<start>[-L<end>]` code spans.
    pub head_sha: Option<String>,
}

/// Options controlling GitHub Flavored Markdown + Mermaid rendering.
#[derive(Debug, Clone, Default)]
pub struct MarkdownRenderOptions<'a> {
    /// Optional 1-click link to an externally hosted interactive HTML report (`--report-url`).
    /// When `None`, no external interactive report link is rendered in the Markdown header.
    pub report_url: Option<&'a str>,
    /// Optional repository link context for workspace-local canon outlinks and PR head line deep links.
    /// When `None`, workspace-local canons and `CodeAnnotation` headers fall back to plain unlinked
    /// code spans, while built-in `standard:` / `extended:` canons still outlink to
    /// `PAIR-code/canon-clerk` on `main`.
    pub repo_context: Option<&'a MarkdownRepoContext>,
    /// Optional maximum Unicode character budget (e.g., GitHub's 65,535-char Checks API limit).
    /// When `Some(limit)`, structure-aware progressive truncation guarantees output stays within
    /// `limit` characters without breaking Mermaid fenced code blocks or `<details>` tags.
    /// When `None`, the full Markdown document is rendered without character-budget truncation.
    pub max_chars: Option<usize>,
}

/// Partitioned Markdown output for GitHub Check Runs (`output.summary` and `output.text`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRunMarkdown {
    /// Executive summary: headline, optional interactive report link, filing/telemetry summary,
    /// and (on `FAIL`) a compact `> [!CAUTION]` failing-canons callout.
    pub summary: String,
    /// Detailed forensic body: Forensic Trial Records (failing first), Active Docket Summary table,
    /// and Mermaid pipeline/telemetry visualizations at the bottom.
    /// `None` when there are no trials, docketed canons, or visualizations.
    pub text: Option<String>,
}

/// Renders a [`ReportModel`] as portable GitHub Flavored Markdown with Mermaid diagrams.
pub fn render_markdown(model: &ReportModel) -> String {
    render_markdown_with_options(model, &MarkdownRenderOptions::default())
}

/// Renders a combined [`ReportModel`] Markdown document (suitable for `$GITHUB_STEP_SUMMARY`)
/// in action-first order (Header → Forensic Trials → Active Docket → Mermaid Visualizations)
/// with optional interactive report link, repository links, and structure-aware character-budget truncation.
pub fn render_markdown_with_options(
    model: &ReportModel,
    opts: &MarkdownRenderOptions<'_>,
) -> String {
    let mut header = String::with_capacity(512);
    write_header(&mut header, model, opts.report_url);

    let Some(limit) = opts.max_chars else {
        let mut out = header;
        if let Some(body) = render_body_section(model, opts.repo_context, None) {
            out.push_str(&body);
        }
        return out;
    };

    if char_len(&header) > limit {
        return truncate_plain_text(&header, limit, "\n\n...(truncated)");
    }

    let remaining = limit.saturating_sub(char_len(&header));
    let mut out = header;
    if let Some(body) = render_body_section(model, opts.repo_context, Some(remaining)) {
        out.push_str(&body);
    }
    out
}

/// Renders a [`ReportModel`] partitioned into GitHub Checks API `output.summary` and `output.text`,
/// each independently honoring `opts.max_chars` via structure-aware progressive truncation.
pub fn render_check_run_markdown(
    model: &ReportModel,
    opts: &MarkdownRenderOptions<'_>,
) -> CheckRunMarkdown {
    let summary = render_check_run_summary_section(model, opts);
    let text = render_body_section(model, opts.repo_context, opts.max_chars);
    CheckRunMarkdown { summary, text }
}

fn char_len(text: &str) -> usize {
    text.chars().count()
}

fn truncate_plain_text(text: &str, max_chars: usize, notice: &str) -> String {
    if char_len(text) <= max_chars {
        return text.to_string();
    }
    let notice_chars = char_len(notice);
    if max_chars <= notice_chars {
        return text.chars().take(max_chars).collect();
    }
    let prefix: String = text.chars().take(max_chars - notice_chars).collect();
    format!("{prefix}{notice}")
}

fn render_check_run_summary_section(
    model: &ReportModel,
    opts: &MarkdownRenderOptions<'_>,
) -> String {
    let mut header = String::with_capacity(512);
    write_header(&mut header, model, opts.report_url);

    let failing_trials: Vec<&CanonLifecycle> = model
        .canons
        .iter()
        .filter(|c| c.audit_summary.is_some() && c.fate == CanonFate::Fail)
        .collect();
    let mut callout = String::new();
    write_failing_canons_callout(&mut callout, &failing_trials, opts.repo_context);

    let Some(limit) = opts.max_chars else {
        let mut out = String::with_capacity(header.len() + callout.len());
        out.push_str(&header);
        out.push_str(&callout);
        return out;
    };

    if char_len(&header) > limit {
        return truncate_plain_text(&header, limit, "\n\n...(truncated)");
    }

    let mut out = header;
    if !callout.is_empty() {
        let remaining = limit.saturating_sub(char_len(&out));
        if char_len(&callout) <= remaining {
            out.push_str(&callout);
        } else if remaining > 32 {
            out.push_str(&truncate_plain_text(
                &callout,
                remaining,
                "\n> … *(truncated)*\n",
            ));
        }
    }
    out
}

fn render_mermaid_sections(model: &ReportModel) -> Vec<String> {
    let mut sieve = String::new();
    write_sieve_mermaid(&mut sieve, model);

    let mut latency = String::new();
    let mut token_volume = String::new();
    let mut burst_tpm = String::new();
    if let Some(tel) = &model.telemetry {
        write_latency_mermaid(&mut latency, tel);
        write_token_volume_mermaid(&mut token_volume, tel);
        write_burst_tpm_mermaid(&mut burst_tpm, tel);
    }

    [sieve, latency, token_volume, burst_tpm]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect()
}

struct BoundedTrialsOutcome {
    omitted_failing: usize,
    omitted_passing: usize,
}

fn append_bounded_trials(
    out: &mut String,
    model: &ReportModel,
    repo_ctx: Option<&MarkdownRepoContext>,
    failing_trials: &[&CanonLifecycle],
    passing_trials: &[&CanonLifecycle],
    has_docket: bool,
    limit: usize,
) -> BoundedTrialsOutcome {
    let total_trials = failing_trials.len() + passing_trials.len();
    if total_trials == 0 {
        return BoundedTrialsOutcome {
            omitted_failing: 0,
            omitted_passing: 0,
        };
    }

    let heading = format!("## Forensic Trial Records ({total_trials})\n\n");
    let all_omitted =
        format_omission_notice(failing_trials.len(), passing_trials.len(), has_docket);
    if char_len(&heading) + char_len(&all_omitted) > limit {
        return BoundedTrialsOutcome {
            omitted_failing: failing_trials.len(),
            omitted_passing: passing_trials.len(),
        };
    }
    out.push_str(&heading);

    let mut omitted_failing = 0usize;
    for (idx, c) in failing_trials.iter().enumerate() {
        let mut block = String::new();
        write_single_trial_record(&mut block, c, model, repo_ctx);
        let rem_fail = failing_trials.len() - idx - 1;
        let reserve = char_len(&format_omission_notice(
            rem_fail,
            passing_trials.len(),
            has_docket,
        ));
        if char_len(out) + char_len(&block) + reserve <= limit {
            out.push_str(&block);
        } else {
            let avail = limit.saturating_sub(char_len(out) + reserve);
            if let Some(compact) = render_compact_failing_trial(c, repo_ctx, avail) {
                out.push_str(&compact);
            } else {
                omitted_failing = failing_trials.len() - idx;
                break;
            }
        }
    }

    if omitted_failing > 0 {
        return BoundedTrialsOutcome {
            omitted_failing,
            omitted_passing: passing_trials.len(),
        };
    }

    let mut omitted_passing = 0usize;
    for (idx, c) in passing_trials.iter().enumerate() {
        let mut block = String::new();
        write_single_trial_record(&mut block, c, model, repo_ctx);
        let rem_pass = passing_trials.len() - idx - 1;
        let reserve = char_len(&format_omission_notice(0, rem_pass, has_docket));
        if char_len(out) + char_len(&block) + reserve <= limit {
            out.push_str(&block);
        } else {
            omitted_passing = passing_trials.len() - idx;
            break;
        }
    }

    BoundedTrialsOutcome {
        omitted_failing,
        omitted_passing,
    }
}

fn render_body_section(
    model: &ReportModel,
    repo_ctx: Option<&MarkdownRepoContext>,
    max_chars: Option<usize>,
) -> Option<String> {
    let (failing_trials, passing_trials): (Vec<&CanonLifecycle>, Vec<&CanonLifecycle>) = model
        .canons
        .iter()
        .filter(|c| c.audit_summary.is_some())
        .partition(|c| c.fate == CanonFate::Fail);

    let mut docket_table = String::new();
    write_docket_table(&mut docket_table, model, repo_ctx);
    let charts = render_mermaid_sections(model);

    if failing_trials.is_empty()
        && passing_trials.is_empty()
        && docket_table.is_empty()
        && charts.is_empty()
    {
        return None;
    }

    let total_trials = failing_trials.len() + passing_trials.len();
    let Some(limit) = max_chars else {
        let mut out = String::with_capacity(2048);
        if total_trials > 0 {
            let _ = writeln!(out, "## Forensic Trial Records ({total_trials})\n");
            for c in failing_trials.iter().chain(passing_trials.iter()) {
                write_single_trial_record(&mut out, c, model, repo_ctx);
            }
        }
        out.push_str(&docket_table);
        for chart in &charts {
            out.push_str(chart);
        }
        return Some(out);
    };

    let mut out = String::with_capacity(2048.min(limit));
    let has_docket = !docket_table.is_empty();
    let trials = append_bounded_trials(
        &mut out,
        model,
        repo_ctx,
        &failing_trials,
        &passing_trials,
        has_docket,
        limit,
    );

    let mut docket_omitted = false;
    if has_docket {
        if trials.omitted_failing == 0
            && trials.omitted_passing == 0
            && char_len(&out) + char_len(&docket_table) <= limit
        {
            out.push_str(&docket_table);
        } else {
            docket_omitted = true;
        }
    }

    if trials.omitted_failing == 0 && trials.omitted_passing == 0 && !docket_omitted {
        for chart in &charts {
            if char_len(&out) + char_len(chart) <= limit {
                out.push_str(chart);
            }
        }
    }

    let notice = format_omission_notice(
        trials.omitted_failing,
        trials.omitted_passing,
        docket_omitted,
    );
    if !notice.is_empty() && char_len(&out) + char_len(&notice) <= limit {
        out.push_str(&notice);
    }

    if out.is_empty() { None } else { Some(out) }
}

fn format_omission_notice(
    omitted_failing: usize,
    omitted_passing: usize,
    docket_omitted: bool,
) -> String {
    let mut parts = Vec::new();
    if omitted_failing > 0 {
        parts.push(format!("{omitted_failing} failing trial record(s)"));
    }
    if omitted_passing > 0 {
        parts.push(format!("{omitted_passing} passing trial record(s)"));
    }
    if docket_omitted {
        parts.push("the Active Docket Summary table".to_string());
    }
    if parts.is_empty() {
        return String::new();
    }
    let joined = match parts.as_slice() {
        [only] => only.clone(),
        [first, second] => format!("{first} and {second}"),
        [first, second, third] => format!("{first}, {second}, and {third}"),
        _ => parts.join(", "),
    };
    format!("> *Note: {joined} omitted to fit GitHub's 65,535-character limit.*\n")
}

fn render_compact_failing_trial(
    c: &CanonLifecycle,
    repo_ctx: Option<&MarkdownRepoContext>,
    max_chars: usize,
) -> Option<String> {
    let score = c.audit_score.map(|s| format!("{s:.2}")).unwrap_or_default();
    let canon_line = canon_source_url(&c.canon_path, repo_ctx)
        .map(|url| format!("**Canon:** [`{}`]({url})\n\n", c.canon_path))
        .unwrap_or_default();
    let prefix = format!(
        "<details open>\n<summary><strong>FAIL ({score})</strong> — <code>{}</code></summary>\n\n{canon_line}",
        c.canon_path
    );
    let suffix = "\n\n</details>\n\n";
    let wrapper_chars = char_len(&prefix) + char_len(suffix);
    if max_chars <= wrapper_chars + 16 {
        return None;
    }
    let body_budget = max_chars - wrapper_chars;
    let raw_summary = c.audit_summary.as_deref().unwrap_or_default();
    let truncated_body = truncate_plain_text(raw_summary, body_budget, "… *(truncated)*");
    Some(format!("{prefix}{truncated_body}{suffix}"))
}
