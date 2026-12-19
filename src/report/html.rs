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

//! Self-contained, zero-external-asset HTML report renderer (`canon-clerk report --format html`).

use super::csp::build_report_csp;
use super::html_sections::write_matrix_card;
use super::html_trials::write_trials_card;
use super::model::{CanonFate, CanonLifecycle, ReportModel};
use super::svg_charts::{escape_xml, render_score_sections};
use super::svg_polarization_data::PolarizationStage;
use super::svg_sankey::{SankeyRender, render_sankey};
use super::svg_telemetry_charts::{
    render_burst_tpm_svg, render_token_volume_svg, render_waterfall_svg,
};
use crate::caseload::VerdictStatus;
use std::fmt::Write as _;

const REPORT_CSS: &str = include_str!("assets/report.css");
const REPORT_JS: &str = include_str!("assets/report.js");

/// Renders a [`ReportModel`] into a self-contained HTML document with inline SVG charts.
pub fn render_html(model: &ReportModel) -> String {
    let mut out = String::with_capacity(16 * 1024);
    let title = model
        .pr_title
        .as_deref()
        .unwrap_or("Canon Clerk — Pipeline Report");
    let csp = build_report_csp(REPORT_JS);
    let _ = write!(
        out,
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"UTF-8\" />\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\" />\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{csp}\" />\n\
         <title>{}</title>\n<style>\n{REPORT_CSS}\n</style>\n</head>\n<body>\n<div class=\"wrap\">\n",
        escape_xml(title)
    );

    write_header(&mut out, model);
    write_failing_canons_callout(&mut out, model);
    write_sankey_card(&mut out, model);
    let next_section = write_score_cards(&mut out, model, 2);
    write_telemetry_charts(&mut out, model, next_section);
    write_classification_card(&mut out, model);
    write_matrix_card(&mut out, model);
    write_trials_card(&mut out, model);

    let _ = write!(
        out,
        "</div>\n<div id=\"svg-tip\" class=\"svg-tip\"></div>\n<script>{REPORT_JS}</script>\n</body>\n</html>\n"
    );
    out
}

fn write_classification_card(out: &mut String, model: &ReportModel) {
    let Some(classification) = model
        .classification
        .as_ref()
        .filter(|c| !c.scores.is_empty())
    else {
        return;
    };
    let _ = write!(
        out,
        "<section class=\"card\"><div class=\"card-hdr\"><h2>Semantic Exhibit Classification</h2>\
         <span class=\"badge mono\">threshold {:.2}</span></div>\
         <table class=\"matrix\"><thead><tr><th>Exhibit</th><th>Matched Classes</th><th>Scores</th></tr></thead><tbody>",
        classification.threshold
    );
    for (exhibit, scores) in &classification.scores {
        let mut matched = Vec::new();
        let mut all_scores = Vec::new();
        for (slug, score) in scores {
            all_scores.push(format!("{slug}={score:.2}"));
            if *score >= classification.threshold {
                matched.push(format!("{slug} ({score:.2})"));
            }
        }
        let matched_text = if matched.is_empty() {
            "—".to_string()
        } else {
            matched.join(", ")
        };
        let _ = write!(
            out,
            "<tr><td class=\"mono\">{}</td><td class=\"mono\">{}</td><td class=\"mono\">{}</td></tr>",
            escape_xml(exhibit),
            escape_xml(&matched_text),
            escape_xml(&all_scores.join(", "))
        );
    }
    out.push_str("</tbody></table></section>\n");
}

fn write_header(out: &mut String, model: &ReportModel) {
    let (badge_cls, badge_txt) = match model.verdict_status {
        Some(VerdictStatus::Pass) => ("badge badge-pass mono", "VERDICT: PASS"),
        Some(VerdictStatus::Fail) => ("badge badge-fail mono", "VERDICT: FAIL"),
        None => ("badge badge-muted mono", "PARTIAL CASELOAD"),
    };
    let title = model
        .pr_title
        .as_deref()
        .unwrap_or("Canon Clerk Pipeline Report");
    let sub = model
        .verdict_summary
        .as_deref()
        .unwrap_or("Offline projection of Caseload evaluation state.");

    let _ = write!(
        out,
        "<header class=\"hdr\"><div class=\"hdr-left\"><div class=\"hdr-badges\">\
         <span class=\"badge mono\">Caseload v1.0</span>\
         <span class=\"{badge_cls}\">{badge_txt}</span>"
    );
    if model.telemetry.is_some() {
        out.push_str("<span class=\"badge mono\">+ Telemetry</span>");
    }
    let _ = writeln!(
        out,
        "</div><h1>{}</h1><p class=\"sub\">{}</p></div></header>",
        escape_xml(title),
        escape_xml(sub)
    );
}

fn write_failing_canons_callout(out: &mut String, model: &ReportModel) {
    let failing: Vec<&CanonLifecycle> = model
        .canons
        .iter()
        .filter(|c| c.fate == CanonFate::Fail)
        .collect();
    if failing.is_empty() {
        return;
    }
    let _ = write!(
        out,
        "<section class=\"fail-callout\" aria-label=\"Failing canons\">\
         <div class=\"fail-callout-hdr\">\
         <span class=\"badge badge-fail mono\">FAILING CANONS ({})</span>\
         <span class=\"sub\">Jump to forensic trial record</span>\
         </div><div class=\"fail-links\">",
        failing.len()
    );
    for c in &failing {
        let duplicate_short = failing
            .iter()
            .filter(|other| other.short_name == c.short_name)
            .count()
            > 1;
        let display = if duplicate_short && !c.pack.is_empty() {
            format!("{}/{}", c.pack, c.short_name)
        } else {
            c.short_name.clone()
        };
        let anchor = escape_xml(&c.anchor_id);
        let _ = write!(
            out,
            "<a class=\"fail-link mono\" href=\"#trial-{anchor}\" data-trial=\"{anchor}\" title=\"{}\">{}</a>",
            escape_xml(&c.canon_path),
            escape_xml(&display)
        );
    }
    out.push_str("</div></section>\n");
}

fn write_sankey_card(out: &mut String, model: &ReportModel) {
    let sankey = render_sankey(model);
    let subtitle = if model.funnel.corpus_count.is_some_and(|c| c > 0) {
        "Canon corpus flowing through <code>discover</code>, <code>docket</code>, <code>admit</code>, <code>vet</code>, and <code>audit</code>."
    } else {
        "Candidate canons flowing through <code>docket</code>, <code>admit</code>, <code>vet</code>, and <code>audit</code>."
    };
    let _ = write!(
        out,
        "<section class=\"card\"><div class=\"card-hdr\"><div>\
         <h2>1. The Caseload Sieve — Canon Attrition Funnel</h2>\
         <p class=\"sub\">{subtitle}</p>\
         </div><div class=\"legend\">\
         <span class=\"leg-item\"><span class=\"swatch\" style=\"background:var(--chart-1)\"></span>Active</span>\
         <span class=\"leg-item\"><span class=\"swatch\" style=\"background:var(--muted);opacity:0.45\"></span>Dismissed</span>\
         <span class=\"leg-item\"><span class=\"swatch\" style=\"background:var(--warning)\"></span>Exception</span>\
         <span class=\"leg-item\"><span class=\"swatch\" style=\"background:var(--error)\"></span>Fail</span>\
         <span class=\"leg-item\"><span class=\"swatch\" style=\"background:var(--success)\"></span>Pass</span>\
         </div></div><div class=\"svg-wrap\">{}</div>",
        sankey.svg
    );
    write_sankey_rider(out, &sankey);
    out.push_str("</section>\n");
}

fn write_sankey_rider(out: &mut String, sankey: &SankeyRender) {
    if !sankey.has_not_run && !sankey.has_skipped {
        return;
    }
    out.push_str("<ul class=\"sankey-rider\">");
    if sankey.has_not_run {
        out.push_str(
            "<li><code>not run</code> &mdash; stage was not scheduled in this invocation.</li>",
        );
    }
    if sankey.has_skipped {
        out.push_str(
            "<li><code>skipped</code> &mdash; stage had no cases to process because upstream stages pruned or cleared all candidates.</li>",
        );
    }
    out.push_str("</ul>");
}

fn stage_legend_html(stage: PolarizationStage) -> &'static str {
    match stage {
        PolarizationStage::Docket | PolarizationStage::Admit => {
            "<span class=\"leg-item\"><span class=\"swatch-dot\" style=\"background:var(--muted);opacity:0.6\"></span>Dismissed</span>\
             <span class=\"leg-item\"><span class=\"swatch-dot\" style=\"background:var(--chart-1)\"></span>Active</span>"
        }
        PolarizationStage::VetExhibits | PolarizationStage::Vet => {
            "<span class=\"leg-item\"><span class=\"swatch-dot\" style=\"background:var(--muted);opacity:0.6\"></span>Neutral</span>\
             <span class=\"leg-item\"><span class=\"swatch-dot\" style=\"background:var(--warning)\"></span>Exception</span>\
             <span class=\"leg-item\"><span class=\"swatch-dot\" style=\"background:var(--chart-1)\"></span>Contested</span>\
             <span class=\"leg-item\"><span class=\"swatch-dot\" style=\"background:var(--success)\"></span>Pass</span>"
        }
        PolarizationStage::Audit => {
            "<span class=\"leg-item\"><span class=\"swatch-dot\" style=\"background:var(--error)\"></span>Fail</span>\
             <span class=\"leg-item\"><span class=\"swatch-dot\" style=\"background:var(--success)\"></span>Pass</span>"
        }
    }
}

fn write_score_cards(out: &mut String, model: &ReportModel, start_section: usize) -> usize {
    let sections = render_score_sections(model);
    let mut num = start_section;
    for sec in sections {
        let _ = writeln!(
            out,
            "<section class=\"card\"><div class=\"card-hdr\"><div>\
             <h2>{num}. {}</h2>\
             <p class=\"sub\">{}</p>\
             </div><div class=\"legend\">{}</div></div><div class=\"svg-wrap\">{}</div></section>",
            sec.title,
            escape_xml(&sec.description),
            stage_legend_html(sec.stage),
            sec.svg
        );
        num += 1;
    }
    num
}

fn write_telemetry_charts(out: &mut String, model: &ReportModel, start_section: usize) {
    let Some(tel) = &model.telemetry else {
        return;
    };
    let wf_svg = render_waterfall_svg(tel);
    let tok_svg = render_token_volume_svg(tel);
    let tpm_svg = render_burst_tpm_svg(tel);
    let n_wf = start_section;
    let n_tok = start_section + 1;
    let n_tpm = start_section + 2;
    let _ = writeln!(
        out,
        "<section class=\"card\"><div>\
         <h2>{n_wf}. Execution Waterfall &amp; Token Profile</h2>\
         <p class=\"sub\">Stage wall-clock latency and token accounting joined from <code>--telemetry</code>.</p>\
         </div><div class=\"svg-wrap\">{wf_svg}</div></section>\
         <div class=\"two-col\">\
         <section class=\"card\"><div>\
         <h2>{n_tok}. Token Volume by Stage</h2>\
         <p class=\"sub\">Prompt vs. output &amp; reasoning token volume per stage.</p>\
         <div class=\"legend\" style=\"margin-top:6px\">\
         <span class=\"leg-item\"><span class=\"swatch\" style=\"background:var(--muted);opacity:0.65\"></span>Prompt</span>\
         <span class=\"leg-item\"><span class=\"swatch\" style=\"background:var(--chart-2)\"></span>Output / Reasoning</span>\
         </div></div><div class=\"svg-wrap\">{tok_svg}</div></section>\
         <section class=\"card\"><div>\
         <h2>{n_tpm}. Effective Burst Rate (TPM) by Stage</h2>\
         <p class=\"sub\">Effective tokens-per-minute burst pressure (<code>tokens / duration</code>) and API call count.</p>\
         </div><div class=\"svg-wrap\">{tpm_svg}</div></section>\
         </div>"
    );
}
