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

//! Section-level GitHub Flavored Markdown and Mermaid emitters shared by
//! `canon-clerk report --format markdown`, GitHub Check Runs, and `$GITHUB_STEP_SUMMARY`.

use super::markdown::MarkdownRepoContext;
use super::markdown_links::{annotation_source_url, canon_source_url, format_canon_markdown_link};
use super::model::{CanonFate, CanonLifecycle, ReportModel};
use super::svg_charts::{format_ms, short_path};
use super::svg_telemetry_charts::stage_burst_tpm;
use super::telemetry_join::{TelemetrySummary, extract_diff_context};
use crate::caseload::{CodeAnnotation, VerdictStatus};
use std::fmt::Write as _;

pub(super) fn write_failing_canons_callout(
    out: &mut String,
    failing_trials: &[&CanonLifecycle],
    repo_ctx: Option<&MarkdownRepoContext<'_>>,
) {
    if failing_trials.is_empty() {
        return;
    }
    let _ = writeln!(out, "> [!CAUTION]");
    let _ = writeln!(out, "> **Failing Canons ({}):**", failing_trials.len());
    for c in failing_trials {
        let canon_link = format_canon_markdown_link(&c.canon_path, repo_ctx);
        let score = c.audit_score.map(|s| format!("{s:.2}")).unwrap_or_default();
        let ann_count = c.annotations.len();
        let meta = match (score.is_empty(), ann_count) {
            (false, 0) => format!(" (`{score}`)"),
            (false, 1) => format!(" (`{score}`, 1 annotation)"),
            (false, n) => format!(" (`{score}`, {n} annotations)"),
            (true, 0) => String::new(),
            (true, 1) => " (1 annotation)".to_string(),
            (true, n) => format!(" ({n} annotations)"),
        };
        let _ = writeln!(out, "> - {canon_link}{meta}");
    }
    out.push('\n');
}

pub(super) fn write_header(out: &mut String, model: &ReportModel, report_url: Option<&str>) {
    let headline = match model.verdict_status {
        Some(VerdictStatus::Pass) => "Canon Clerk Report — PASS",
        Some(VerdictStatus::Fail) => "Canon Clerk Report — FAIL",
        None => "Canon Clerk Report — Partial Caseload",
    };
    let _ = writeln!(out, "# {headline}\n");
    if let Some(url) = report_url {
        let _ = writeln!(out, "[View interactive HTML report →](<{url}>)\n");
    }
    if let Some(title) = &model.pr_title {
        let _ = writeln!(out, "**Filing:** `{title}`  ");
    }
    if let Some(summary) = &model.verdict_summary {
        let _ = writeln!(out, "**Summary:** {summary}  ");
    }
    if let Some(tel) = &model.telemetry {
        let _ = writeln!(
            out,
            "**Telemetry:** `{}` wall-clock · `{}` total tokens (`{}` output tokens)\n",
            format_ms(tel.total_duration_ms),
            tel.total_tokens,
            tel.total_completion_tokens
        );
    } else {
        out.push('\n');
    }
}

fn write_sieve_mermaid_leading(out: &mut String, model: &ReportModel) -> &'static str {
    let f = &model.funnel;
    if let Some(corpus) = f.corpus_count.filter(|&c| c > 0) {
        let _ = writeln!(out, "    C[\"corpus<br/>{corpus} canons\"]");
        if f.candidates > 0 {
            let _ = writeln!(
                out,
                "    C -->|{}| D[\"discover<br/>{} candidates\"]",
                f.candidates, f.candidates
            );
        }
        let untriggered = f
            .untriggered
            .unwrap_or_else(|| corpus.saturating_sub(f.candidates));
        if untriggered > 0 {
            let _ = writeln!(
                out,
                "    C -.->|{untriggered}| UT[\"Un-triggered<br/>0 tokens\"]"
            );
        }
    } else {
        let _ = writeln!(out, "    D[\"discover<br/>{} candidates\"]", f.candidates);
    }
    if let (Some(fwd), Some(pruned)) = (f.classify_forwarded, f.classify_pruned) {
        if fwd > 0 {
            let _ = writeln!(out, "    D -->|{fwd}| CL[\"classify<br/>{fwd} forwarded\"]");
        }
        if pruned > 0 {
            let _ = writeln!(
                out,
                "    D -.->|{pruned}| CP[\"Pruned<br/>semantic-class\"]"
            );
        }
        "CL"
    } else {
        "D"
    }
}

pub(super) fn write_sieve_mermaid(out: &mut String, model: &ReportModel) {
    let f = &model.funnel;
    let has_corpus = f.corpus_count.is_some_and(|c| c > 0);
    if f.candidates == 0 && !has_corpus {
        return;
    }
    let _ = writeln!(out, "## The Caseload Sieve\n\n```mermaid\nflowchart LR");
    let docket_src = write_sieve_mermaid_leading(out, model);
    if f.docketed > 0 {
        let _ = writeln!(
            out,
            "    {docket_src} -->|{}| DK[\"docket<br/>{} active\"]",
            f.docketed, f.docketed
        );
    }
    if f.dismissed > 0 {
        let _ = writeln!(
            out,
            "    {docket_src} -.->|{}| DM[\"Dismissed<br/><{:.2}\"]",
            f.dismissed, model.thresholds.docket
        );
    }
    if f.admitted_cases > 0 {
        let _ = writeln!(
            out,
            "    DK -->|{}| AD[\"admit<br/>{} exhibits\"]",
            f.admitted_cases, f.admitted_exhibits
        );
    }
    if f.excluded_cases > 0 {
        let _ = writeln!(out, "    DK -.->|{}| EX[\"No Exhibits\"]", f.excluded_cases);
    }
    if f.contested > 0 {
        let _ = writeln!(
            out,
            "    AD -->|{}| CT[\"Contested<br/><0.80\"]",
            f.contested
        );
    }
    if f.vetted > 0 {
        let _ = writeln!(
            out,
            "    AD -->|{}| VT[\"Vetted (PASS)<br/>0 out tok\"]",
            f.vetted
        );
    }
    if f.audit_failed > 0 {
        let _ = writeln!(
            out,
            "    CT -->|{}| FL[\"FAIL ({})\"]",
            f.audit_failed, f.audit_failed
        );
    }
    if f.audit_passed > 0 {
        let _ = writeln!(
            out,
            "    CT -->|{}| PA[\"PASS ({})\"]",
            f.audit_passed, f.audit_passed
        );
    }
    let _ = writeln!(out, "```\n");
}

fn nice_axis_max(max_val: u64) -> u64 {
    if max_val == 0 {
        return 100;
    }
    let mut mag = 1_u64;
    while mag.saturating_mul(10) <= max_val {
        mag = mag.saturating_mul(10);
    }
    let step = (mag / 10).max(10);
    ((max_val / step) + 1).saturating_mul(step)
}

pub(super) fn write_latency_mermaid(out: &mut String, telemetry: &TelemetrySummary) {
    let stages: Vec<_> = telemetry
        .stages
        .iter()
        .filter(|s| s.duration_ms > 0)
        .collect();
    if stages.is_empty() {
        return;
    }
    let max_ms = stages.iter().map(|s| s.duration_ms).max().unwrap_or(100);
    let y_max = nice_axis_max(max_ms);
    let labels: Vec<&str> = stages.iter().map(|s| s.stage.as_str()).collect();
    let values: Vec<String> = stages.iter().map(|s| s.duration_ms.to_string()).collect();

    let _ = writeln!(
        out,
        "## Stage Latency\n\n```mermaid\nxychart-beta horizontal"
    );
    let _ = writeln!(out, "    title \"Wall-Clock Latency by Stage (ms)\"");
    let _ = writeln!(out, "    x-axis [{}]", labels.join(", "));
    let _ = writeln!(out, "    y-axis \"Duration (ms)\" 0 --> {y_max}");
    let _ = writeln!(out, "    bar [{}]", values.join(", "));
    let _ = writeln!(out, "```\n");
}

pub(super) fn write_token_volume_mermaid(out: &mut String, telemetry: &TelemetrySummary) {
    let stages: Vec<(&str, u64)> = telemetry
        .stages
        .iter()
        .filter_map(|s| {
            let output_reasoning = s.completion_tokens.saturating_add(s.reasoning_tokens);
            let total = s
                .prompt_tokens
                .saturating_add(output_reasoning)
                .max(s.total_tokens);
            (total > 0).then_some((s.stage.as_str(), total))
        })
        .collect();
    if stages.is_empty() {
        return;
    }
    let max_tok = stages.iter().map(|&(_, v)| v).max().unwrap_or(100);
    let y_max = nice_axis_max(max_tok);
    let labels: Vec<&str> = stages.iter().map(|&(lbl, _)| lbl).collect();
    let values: Vec<String> = stages.iter().map(|&(_, v)| v.to_string()).collect();

    let _ = writeln!(
        out,
        "## Token Volume by Stage\n\n```mermaid\nxychart-beta horizontal"
    );
    let _ = writeln!(out, "    title \"Total Tokens by Stage\"");
    let _ = writeln!(out, "    x-axis [{}]", labels.join(", "));
    let _ = writeln!(out, "    y-axis \"Tokens\" 0 --> {y_max}");
    let _ = writeln!(out, "    bar [{}]", values.join(", "));
    let _ = writeln!(out, "```\n");
}

pub(super) fn write_burst_tpm_mermaid(out: &mut String, telemetry: &TelemetrySummary) {
    let stages: Vec<(&str, u64)> = telemetry
        .stages
        .iter()
        .filter_map(|s| {
            let tpm = stage_burst_tpm(s.total_tokens, s.duration_ms).round() as u64;
            (tpm > 0).then_some((s.stage.as_str(), tpm))
        })
        .collect();
    if stages.is_empty() {
        return;
    }
    let max_tpm = stages.iter().map(|&(_, v)| v).max().unwrap_or(100);
    let y_max = nice_axis_max(max_tpm);
    let labels: Vec<&str> = stages.iter().map(|&(lbl, _)| lbl).collect();
    let values: Vec<String> = stages.iter().map(|&(_, v)| v.to_string()).collect();

    let _ = writeln!(
        out,
        "## Effective Burst Rate (TPM)\n\n```mermaid\nxychart-beta horizontal"
    );
    let _ = writeln!(out, "    title \"Effective Burst Rate by Stage (TPM)\"");
    let _ = writeln!(out, "    x-axis [{}]", labels.join(", "));
    let _ = writeln!(out, "    y-axis \"Tokens / min\" 0 --> {y_max}");
    let _ = writeln!(out, "    bar [{}]", values.join(", "));
    let _ = writeln!(out, "```\n");
}

pub(super) fn write_single_trial_record(
    out: &mut String,
    c: &CanonLifecycle,
    model: &ReportModel,
    repo_ctx: Option<&MarkdownRepoContext<'_>>,
) {
    let open = if c.fate == CanonFate::Fail {
        " open"
    } else {
        ""
    };
    let status_lbl = match c.audit_status {
        Some(VerdictStatus::Fail) => "FAIL",
        Some(VerdictStatus::Pass) => "PASS",
        None => "AUDIT",
    };
    let score = c.audit_score.map(|s| format!("{s:.2}")).unwrap_or_default();
    let _ = writeln!(
        out,
        "<details{open}>\n<summary><strong>{status_lbl} ({score})</strong> — <code>{}</code></summary>\n",
        c.canon_path
    );
    if let Some(url) = canon_source_url(&c.canon_path, repo_ctx) {
        let _ = writeln!(out, "**Canon:** [`{}`]({url})\n", c.canon_path);
    }
    let admitted: Vec<&str> = c
        .exhibits
        .iter()
        .filter(|e| e.admitted)
        .map(|e| e.exhibit_path.as_str())
        .collect();
    if !admitted.is_empty() {
        let _ = writeln!(out, "**Admitted exhibits:** `{}`\n", admitted.join("`, `"));
    }
    if let Some(summary) = &c.audit_summary {
        let _ = writeln!(out, "{summary}\n");
    }
    if let Some(remediation) = &c.audit_remediation {
        if remediation.contains('\n') {
            let _ = writeln!(out, "**Remediation:**\n\n{remediation}\n");
        } else {
            let _ = writeln!(out, "**Remediation:** {remediation}\n");
        }
    }
    for ann in &c.annotations {
        write_markdown_annotation(
            out,
            ann,
            model.diff_patches.get(&ann.path).map(String::as_str),
            repo_ctx,
        );
    }
    let _ = writeln!(out, "</details>\n");
}

fn write_markdown_annotation(
    out: &mut String,
    ann: &CodeAnnotation,
    patch: Option<&str>,
    repo_ctx: Option<&MarkdownRepoContext<'_>>,
) {
    let span = if ann.start_line == ann.end_line {
        format!("L{}", ann.start_line)
    } else {
        format!("L{}-L{}", ann.start_line, ann.end_line)
    };
    if let Some(url) = annotation_source_url(ann, repo_ctx) {
        let _ = writeln!(
            out,
            "**[`{}:{span}`]({url})** (`{}`)\n",
            ann.path,
            ann.annotation_level.as_str()
        );
    } else {
        let _ = writeln!(
            out,
            "**`{}:{span}`** (`{}`)\n",
            ann.path,
            ann.annotation_level.as_str()
        );
    }
    if let Some(raw_patch) = patch {
        let lines = extract_diff_context(raw_patch, ann.start_line..=ann.end_line, 2);
        if !lines.is_empty() {
            let _ = writeln!(out, "```diff");
            for l in lines {
                let _ = writeln!(out, "{} {}", l.prefix, l.text);
            }
            let _ = writeln!(out, "```\n");
        }
    }
    let _ = writeln!(out, "> {}\n", ann.message);
}

pub(super) fn write_docket_table(
    out: &mut String,
    model: &ReportModel,
    repo_ctx: Option<&MarkdownRepoContext<'_>>,
) {
    let docketed: Vec<&CanonLifecycle> = model.canons.iter().filter(|c| c.docketed).collect();
    if docketed.is_empty() {
        return;
    }
    let _ = writeln!(
        out,
        "## Active Docket Summary ({})\n\n<details>\n<summary>Expand {} docketed canon(s)</summary>\n",
        docketed.len(),
        docketed.len()
    );
    let _ = writeln!(
        out,
        "| Canon | `docket` | Admitted Exhibits | `vet` | Outcome |"
    );
    let _ = writeln!(out, "| :--- | :---: | :--- | :---: | :---: |");
    for c in docketed {
        let dk = c
            .docket_score
            .map(|s| format!("`{s:.2}`"))
            .unwrap_or_else(|| "—".to_string());
        let vt = c
            .vet_score
            .map(|s| format!("`{s:.2}`"))
            .unwrap_or_else(|| "—".to_string());
        let admitted: Vec<String> = c
            .exhibits
            .iter()
            .filter(|e| e.admitted)
            .map(|e| {
                format!(
                    "`{}` ({:.2})",
                    short_path(&e.exhibit_path),
                    e.admissibility_score
                )
            })
            .collect();
        let ex_cell = if admitted.is_empty() {
            "*none*".to_string()
        } else {
            admitted.join(", ")
        };
        let outcome = match c.fate {
            CanonFate::Fail => format!("**FAIL** `{:.2}`", c.audit_score.unwrap_or(0.0)),
            CanonFate::AuditPass => format!("**PASS** `{:.2}`", c.audit_score.unwrap_or(1.0)),
            CanonFate::Vetted => "vetted".to_string(),
            CanonFate::AdmitExcluded => "0 exhibits".to_string(),
            CanonFate::DocketDismissed => "dismissed".to_string(),
            CanonFate::ClassifyPruned => "classify pruned".to_string(),
            CanonFate::Pending => "pending".to_string(),
        };
        let canon_cell = format_canon_markdown_link(&c.canon_path, repo_ctx);
        let _ = writeln!(
            out,
            "| {canon_cell} | {dk} | {ex_cell} | {vt} | {outcome} |"
        );
    }
    let _ = writeln!(out, "\n</details>\n");
}
