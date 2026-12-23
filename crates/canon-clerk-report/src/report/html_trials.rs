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

//! Forensic HTML trial records, diff-anchored code annotations, and safe Markdown rendering.

use super::html_sections::fate_badge_html;
use super::model::{CanonFate, CanonLifecycle, ReportModel};
use super::svg_charts::{escape_xml, format_ms};
use super::telemetry_join::extract_diff_context;
use crate::caseload::CodeAnnotation;
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use std::fmt::Write as _;

fn write_trial_summary_meta(out: &mut String, c: &super::model::CanonLifecycle) {
    if let Some(dk) = c.docket_score {
        let _ = write!(out, "docket {dk:.2} ");
    }
    if let Some(vt) = c.vet_score {
        let _ = write!(out, "&middot; vet {vt:.2} ");
    }
    if let Some(p) = c.vet_construct_present_score {
        let _ = write!(out, "&middot; present {p:.2} ");
    }
    if let Some(s) = c.vet_exception_satisfied_score {
        let _ = write!(out, "&middot; exc_sat {s:.2} ");
    }
    if let Some(d) = c.vet_diff_triggered_score {
        let _ = write!(out, "&middot; diff {d:.2} ");
    }
    if let Some(e) = c.vet_evidence_sufficient_score {
        let _ = write!(out, "&middot; ev {e:.2} ");
    }
    if let Some(r) = c.vet_revet_outcome {
        let _ = write!(out, "&middot; re-vet {} ", r.as_str());
    }
    if let Some(ms) = c.audit_latency_ms {
        let _ = write!(out, "&middot; {}", format_ms(ms));
    }
}

pub(crate) fn write_trials_card(out: &mut String, model: &ReportModel) {
    let trials: Vec<&CanonLifecycle> = model
        .canons
        .iter()
        .filter(|c| c.audit_summary.is_some())
        .collect();
    if trials.is_empty() {
        return;
    }
    let _ = write!(
        out,
        "<section class=\"card\"><div><h2>Forensic Trial Records ({})</h2>\
         <p class=\"sub\">Substantive <code>audit</code> decrees rendered as Markdown with diff-anchored <code>annotations[]</code>.</p>\
         </div><div class=\"trial-list\">",
        trials.len()
    );
    for c in trials {
        let is_fail = c.fate == CanonFate::Fail;
        let cls = if is_fail { "trial trial-fail" } else { "trial" };
        let open = if is_fail { " open" } else { "" };
        let _ = write!(
            out,
            "<details id=\"trial-{}\" class=\"{cls}\"{open}><summary>\
             <div style=\"display:flex;align-items:center;gap:8px;min-width:0\">{}<span class=\"mono\" style=\"font-weight:600;word-break:break-all\">{}</span></div>\
             <div class=\"sub mono\">",
            escape_xml(&c.anchor_id),
            fate_badge_html(c, &model.thresholds),
            escape_xml(&c.canon_path)
        );
        write_trial_summary_meta(out, c);
        out.push_str("</div></summary><div class=\"trial-body\">");

        let admitted: Vec<&str> = c
            .exhibits
            .iter()
            .filter(|e| e.admitted)
            .map(|e| e.exhibit_path.as_str())
            .collect();
        if !admitted.is_empty() {
            out.push_str("<div class=\"ex-pills\"><span class=\"sub\">Admitted exhibits:</span>");
            for path in admitted {
                let _ = write!(out, "<code class=\"ex-excl\">{}</code>", escape_xml(path));
            }
            out.push_str("</div>");
        }
        if let Some(summary) = &c.audit_summary {
            let _ = write!(
                out,
                "<div class=\"prose\">{}</div>",
                render_safe_markdown(summary)
            );
        }
        if let Some(remediation) = &c.audit_remediation {
            let _ = write!(
                out,
                "<div class=\"remediation-card\"><div class=\"remediation-hdr\">Remediation</div>\
                 <div class=\"prose\">{}</div></div>",
                render_safe_markdown(remediation)
            );
        }
        for ann in &c.annotations {
            write_html_annotation(
                out,
                ann,
                model.diff_patches.get(&ann.path).map(String::as_str),
            );
        }
        out.push_str("</div></details>");
    }
    out.push_str("</div></section>\n");
}

fn write_html_annotation(out: &mut String, ann: &CodeAnnotation, patch: Option<&str>) {
    let span = if ann.start_line == ann.end_line {
        format!("L{}", ann.start_line)
    } else {
        format!("L{}&ndash;L{}", ann.start_line, ann.end_line)
    };
    let lvl = ann.annotation_level.as_str();
    let badge_cls = match lvl {
        "failure" => "badge badge-fail mono",
        "warning" => "badge badge-warn mono",
        _ => "badge mono",
    };
    let _ = write!(
        out,
        "<div class=\"ann-card\"><div class=\"ann-hdr mono\">\
         <span>{}<span class=\"sub\">:{span}</span></span>\
         <span class=\"{badge_cls}\">{lvl}</span></div>",
        escape_xml(&ann.path)
    );
    if let Some(raw_patch) = patch {
        let lines = extract_diff_context(raw_patch, ann.start_line..=ann.end_line, 2);
        if !lines.is_empty() {
            out.push_str("<div class=\"ann-diff mono\"><table>");
            for l in lines {
                let cls = if l.highlighted { " class=\"hit\"" } else { "" };
                let mark = if l.highlighted { "&#9658; " } else { "" };
                let _ = write!(
                    out,
                    "<tr{cls}><td class=\"ln\">{mark}{}</td><td class=\"pf\">{}</td><td class=\"code-line\">{}</td></tr>",
                    l.line_number,
                    l.prefix,
                    escape_xml(&l.text)
                );
            }
            out.push_str("</table></div>");
        }
    }
    let _ = write!(
        out,
        "<div class=\"ann-msg prose\">{}</div></div>",
        render_safe_markdown(&ann.message)
    );
}

/// Renders Markdown prose to XSS-safe HTML using `pulldown-cmark`, escaping all raw HTML tokens.
pub(crate) fn render_safe_markdown(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 32);
    for event in Parser::new(input) {
        match event {
            Event::Start(Tag::Paragraph) => out.push_str("<p>"),
            Event::End(TagEnd::Paragraph) => out.push_str("</p>"),
            Event::Start(Tag::Strong) => out.push_str("<strong>"),
            Event::End(TagEnd::Strong) => out.push_str("</strong>"),
            Event::Start(Tag::Emphasis) => out.push_str("<em>"),
            Event::End(TagEnd::Emphasis) => out.push_str("</em>"),
            Event::Start(Tag::List(None)) => out.push_str("<ul>"),
            Event::End(TagEnd::List(false)) => out.push_str("</ul>"),
            Event::Start(Tag::List(Some(_))) => out.push_str("<ol>"),
            Event::End(TagEnd::List(true)) => out.push_str("</ol>"),
            Event::Start(Tag::Item) => out.push_str("<li>"),
            Event::End(TagEnd::Item) => out.push_str("</li>"),
            Event::Start(Tag::CodeBlock(_)) => out.push_str("<pre><code>"),
            Event::End(TagEnd::CodeBlock) => out.push_str("</code></pre>"),
            Event::Code(code) => {
                let _ = write!(out, "<code>{}</code>", escape_xml(&code));
            }
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                out.push_str(&escape_xml(&text));
            }
            Event::SoftBreak => out.push(' '),
            Event::HardBreak => out.push_str("<br/>"),
            _ => {}
        }
    }
    out
}
