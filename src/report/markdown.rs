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

//! GitHub Flavored Markdown + Mermaid renderer for `canon-clerk report --format markdown`.

use super::model::{CanonFate, CanonLifecycle, ReportModel};
use super::svg_charts::{format_ms, short_path};
use super::telemetry_join::{TelemetrySummary, extract_diff_context};
use crate::caseload::{CodeAnnotation, VerdictStatus};
use std::fmt::Write as _;

/// Renders a [`ReportModel`] as portable GitHub Flavored Markdown with Mermaid diagrams.
pub fn render_markdown(model: &ReportModel) -> String {
    let mut out = String::with_capacity(4096);
    write_header(&mut out, model);
    write_kpi_table(&mut out, model);
    write_sieve_mermaid(&mut out, model);
    if let Some(tel) = &model.telemetry {
        write_latency_mermaid(&mut out, tel);
    }
    write_trial_records(&mut out, model);
    write_docket_table(&mut out, model);
    out
}

fn write_header(out: &mut String, model: &ReportModel) {
    let headline = match model.verdict_status {
        Some(VerdictStatus::Pass) => "Canon Clerk Report — PASS",
        Some(VerdictStatus::Fail) => "Canon Clerk Report — FAIL",
        None => "Canon Clerk Report — Partial Caseload",
    };
    let _ = writeln!(out, "# {headline}\n");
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

fn write_kpi_table(out: &mut String, model: &ReportModel) {
    let f = &model.funnel;
    let _ = writeln!(
        out,
        "| `discover` | `docket` | `admit` | `vet` | `audit` |\n\
         | :---: | :---: | :---: | :---: | :---: |\n\
         | **{}** candidates | **{}** active (*{}* dismissed) | **{}** cases · **{}** exhibits | **{}** vetted · **{}** contested | **{}** pass · **{}** fail |\n",
        f.candidates,
        f.docketed,
        f.dismissed,
        f.admitted_cases,
        f.admitted_exhibits,
        f.vetted,
        f.contested,
        f.audit_passed,
        f.audit_failed
    );
}

fn write_sieve_mermaid(out: &mut String, model: &ReportModel) {
    let f = &model.funnel;
    if f.candidates == 0 {
        return;
    }
    let _ = writeln!(out, "## 1. The Caseload Sieve\n\n```mermaid\nflowchart LR");
    let _ = writeln!(out, "    D[\"discover<br/>{} candidates\"]", f.candidates);
    if f.docketed > 0 {
        let _ = writeln!(
            out,
            "    D -->|{}| DK[\"docket<br/>{} active\"]",
            f.docketed, f.docketed
        );
    }
    if f.dismissed > 0 {
        let _ = writeln!(
            out,
            "    D -.->|{}| DM[\"Dismissed<br/><0.50\"]",
            f.dismissed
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
        let _ = writeln!(out, "    AD -->|{}| VT[\"Vetted<br/>0 out tok\"]", f.vetted);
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
    if f.vetted > 0 {
        let _ = writeln!(
            out,
            "    VT -->|{}| PV[\"PASS on papers ({})\"]",
            f.vetted, f.vetted
        );
    }
    let _ = writeln!(out, "```\n");
}

fn write_latency_mermaid(out: &mut String, telemetry: &TelemetrySummary) {
    let stages: Vec<_> = telemetry
        .stages
        .iter()
        .filter(|s| s.duration_ms > 0)
        .collect();
    if stages.is_empty() {
        return;
    }
    let max_ms = stages.iter().map(|s| s.duration_ms).max().unwrap_or(100);
    let y_max = ((max_ms / 1000) + 1) * 1000;
    let labels: Vec<&str> = stages.iter().map(|s| s.stage.as_str()).collect();
    let values: Vec<String> = stages.iter().map(|s| s.duration_ms.to_string()).collect();

    let _ = writeln!(
        out,
        "## 2. Stage Latency (`--log-file`)\n\n```mermaid\nxychart-beta"
    );
    let _ = writeln!(out, "    title \"Wall-Clock Latency by Stage (ms)\"");
    let _ = writeln!(out, "    x-axis [{}]", labels.join(", "));
    let _ = writeln!(out, "    y-axis \"Duration (ms)\" 0 --> {y_max}");
    let _ = writeln!(out, "    bar [{}]", values.join(", "));
    let _ = writeln!(out, "```\n");
}

fn write_trial_records(out: &mut String, model: &ReportModel) {
    let trials: Vec<&CanonLifecycle> = model
        .canons
        .iter()
        .filter(|c| c.audit_summary.is_some())
        .collect();
    if trials.is_empty() {
        return;
    }
    let _ = writeln!(out, "## Forensic Trial Records ({})\n", trials.len());
    for c in trials {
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
        for ann in &c.annotations {
            write_markdown_annotation(
                out,
                ann,
                model.diff_patches.get(&ann.path).map(String::as_str),
            );
        }
        let _ = writeln!(out, "</details>\n");
    }
}

fn write_markdown_annotation(out: &mut String, ann: &CodeAnnotation, patch: Option<&str>) {
    let span = if ann.start_line == ann.end_line {
        format!("L{}", ann.start_line)
    } else {
        format!("L{}-L{}", ann.start_line, ann.end_line)
    };
    let _ = writeln!(
        out,
        "**`{}:{span}`** (`{}`)\n",
        ann.path,
        ann.annotation_level.as_str()
    );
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

fn write_docket_table(out: &mut String, model: &ReportModel) {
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
            CanonFate::Pending => "pending".to_string(),
        };
        let _ = writeln!(
            out,
            "| `{}` | {dk} | {ex_cell} | {vt} | {outcome} |",
            c.canon_path
        );
    }
    let _ = writeln!(out, "\n</details>");
}
