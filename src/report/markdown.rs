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

use super::markdown_sections::{
    write_burst_tpm_mermaid, write_docket_table, write_header, write_kpi_table,
    write_latency_mermaid, write_sieve_mermaid, write_single_trial_record,
    write_token_volume_mermaid,
};
use super::model::{CanonFate, CanonLifecycle, ReportModel};
use std::fmt::Write as _;

/// Options controlling GitHub Flavored Markdown + Mermaid rendering.
#[derive(Debug, Clone, Default)]
pub struct MarkdownRenderOptions<'a> {
    /// Optional 1-click link to an externally hosted interactive HTML report (`--report-url`).
    /// When `None`, no external interactive report link is rendered in the Markdown header.
    pub report_url: Option<&'a str>,
    /// Optional maximum Unicode character budget (e.g., GitHub's 65,535-char Checks API limit).
    /// When `Some(limit)`, structure-aware progressive truncation guarantees output stays within
    /// `limit` characters without breaking Mermaid fenced code blocks or `<details>` tags.
    /// When `None`, the full Markdown document is rendered without character-budget truncation.
    pub max_chars: Option<usize>,
}

/// Partitioned Markdown output for GitHub Check Runs (`output.summary` and `output.text`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRunMarkdown {
    /// Executive summary: headline, optional report link, KPI table, Mermaid sieve, and optional Mermaid telemetry charts.
    pub summary: String,
    /// Detailed forensic body: collapsible `<details>` Trial Records and collapsible Active Docket Summary table.
    /// `None` when there are neither trial records nor docketed canons.
    pub text: Option<String>,
}

/// Renders a [`ReportModel`] as portable GitHub Flavored Markdown with Mermaid diagrams.
pub fn render_markdown(model: &ReportModel) -> String {
    render_markdown_with_options(model, &MarkdownRenderOptions::default())
}

/// Renders a combined [`ReportModel`] Markdown document (suitable for `$GITHUB_STEP_SUMMARY`)
/// with optional interactive report link and structure-aware character-budget truncation.
pub fn render_markdown_with_options(
    model: &ReportModel,
    opts: &MarkdownRenderOptions<'_>,
) -> String {
    let mut out = render_summary_section(model, opts.report_url, opts.max_chars);
    if let Some(classification) = model
        .classification
        .as_ref()
        .filter(|c| !c.scores.is_empty())
    {
        let _ = writeln!(
            out,
            "\n### Semantic Exhibit Classification (threshold {:.2})\n",
            classification.threshold
        );
        out.push_str("| Exhibit | Matched Classes | Scores |\n| :--- | :--- | :--- |\n");
        for (exhibit, scores) in &classification.scores {
            let mut matched = Vec::new();
            let mut all_scores = Vec::new();
            for (slug, score) in scores {
                all_scores.push(format!("`{slug}`={score:.2}"));
                if *score >= classification.threshold {
                    matched.push(format!("`{slug}` ({score:.2})"));
                }
            }
            let matched_str = if matched.is_empty() {
                "—".to_string()
            } else {
                matched.join(", ")
            };
            let _ = writeln!(
                out,
                "| `{exhibit}` | {matched_str} | {} |",
                all_scores.join(", ")
            );
        }
    }
    let remaining = opts
        .max_chars
        .map(|limit| limit.saturating_sub(char_len(&out)));
    if let Some(details) = render_details_section(model, remaining) {
        out.push_str(&details);
    }
    out
}

/// Renders a [`ReportModel`] partitioned into GitHub Checks API `output.summary` and `output.text`,
/// each independently honoring `opts.max_chars` via structure-aware progressive truncation.
pub fn render_check_run_markdown(
    model: &ReportModel,
    opts: &MarkdownRenderOptions<'_>,
) -> CheckRunMarkdown {
    let summary = render_summary_section(model, opts.report_url, opts.max_chars);
    let text = render_details_section(model, opts.max_chars);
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

fn render_summary_section(
    model: &ReportModel,
    report_url: Option<&str>,
    max_chars: Option<usize>,
) -> String {
    let mut header = String::with_capacity(512);
    write_header(&mut header, model, report_url);

    let mut kpi = String::with_capacity(512);
    write_kpi_table(&mut kpi, model);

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

    let Some(limit) = max_chars else {
        let mut out = String::with_capacity(
            header.len()
                + kpi.len()
                + sieve.len()
                + latency.len()
                + token_volume.len()
                + burst_tpm.len(),
        );
        out.push_str(&header);
        out.push_str(&kpi);
        out.push_str(&sieve);
        out.push_str(&latency);
        out.push_str(&token_volume);
        out.push_str(&burst_tpm);
        return out;
    };

    let mut out = format!("{header}{kpi}");
    if char_len(&out) > limit {
        return truncate_plain_text(&out, limit, "\n\n...(truncated)");
    }

    for section in [&sieve, &latency, &token_volume, &burst_tpm] {
        if !section.is_empty() && char_len(&out) + char_len(section) <= limit {
            out.push_str(section);
        }
    }
    out
}

fn render_details_section(model: &ReportModel, max_chars: Option<usize>) -> Option<String> {
    let (failing_trials, passing_trials): (Vec<&CanonLifecycle>, Vec<&CanonLifecycle>) = model
        .canons
        .iter()
        .filter(|c| c.audit_summary.is_some())
        .partition(|c| c.fate == CanonFate::Fail);

    let mut docket_table = String::new();
    write_docket_table(&mut docket_table, model);

    if failing_trials.is_empty() && passing_trials.is_empty() && docket_table.is_empty() {
        return None;
    }

    let total_trials = failing_trials.len() + passing_trials.len();

    let Some(limit) = max_chars else {
        let mut out = String::with_capacity(2048);
        if total_trials > 0 {
            let _ = writeln!(out, "## Forensic Trial Records ({total_trials})\n");
            for c in failing_trials.iter().chain(passing_trials.iter()) {
                write_single_trial_record(&mut out, c, model);
            }
        }
        out.push_str(&docket_table);
        return Some(out);
    };

    let mut out = String::with_capacity(2048.min(limit));
    let mut omitted_failing = 0usize;
    let mut omitted_passing = 0usize;
    let mut docket_omitted = false;
    let has_docket = !docket_table.is_empty();

    if total_trials > 0 {
        let heading = format!("## Forensic Trial Records ({total_trials})\n\n");
        let all_omitted_notice =
            format_omission_notice(failing_trials.len(), passing_trials.len(), has_docket);
        if char_len(&heading) + char_len(&all_omitted_notice) <= limit {
            out.push_str(&heading);

            for (idx, c) in failing_trials.iter().enumerate() {
                let mut block = String::new();
                write_single_trial_record(&mut block, c, model);
                let rem_fail = failing_trials.len() - idx - 1;
                let reserve = char_len(&format_omission_notice(
                    rem_fail,
                    passing_trials.len(),
                    has_docket,
                ));
                if char_len(&out) + char_len(&block) + reserve <= limit {
                    out.push_str(&block);
                } else {
                    let avail = limit.saturating_sub(char_len(&out) + reserve);
                    if let Some(compact) = render_compact_failing_trial(c, avail) {
                        out.push_str(&compact);
                    } else {
                        omitted_failing = failing_trials.len() - idx;
                        break;
                    }
                }
            }

            if omitted_failing == 0 {
                for (idx, c) in passing_trials.iter().enumerate() {
                    let mut block = String::new();
                    write_single_trial_record(&mut block, c, model);
                    let rem_pass = passing_trials.len() - idx - 1;
                    let reserve = char_len(&format_omission_notice(0, rem_pass, has_docket));
                    if char_len(&out) + char_len(&block) + reserve <= limit {
                        out.push_str(&block);
                    } else {
                        omitted_passing = passing_trials.len() - idx;
                        break;
                    }
                }
            } else {
                omitted_passing = passing_trials.len();
            }
        } else {
            omitted_failing = failing_trials.len();
            omitted_passing = passing_trials.len();
        }
    }

    if has_docket {
        if omitted_failing == 0
            && omitted_passing == 0
            && char_len(&out) + char_len(&docket_table) <= limit
        {
            out.push_str(&docket_table);
        } else {
            docket_omitted = true;
        }
    }

    let notice = format_omission_notice(omitted_failing, omitted_passing, docket_omitted);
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

fn render_compact_failing_trial(c: &CanonLifecycle, max_chars: usize) -> Option<String> {
    let score = c.audit_score.map(|s| format!("{s:.2}")).unwrap_or_default();
    let prefix = format!(
        "<details open>\n<summary><strong>FAIL ({score})</strong> — <code>{}</code></summary>\n\n",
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
