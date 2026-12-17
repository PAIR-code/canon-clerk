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

//! HTML matrix, forensic trial cards, diff-anchored annotations, and safe Markdown rendering.

use super::model::{
    CanonFate, CanonLifecycle, ExhibitEntry, ReportModel, StageThresholds, VetClearance,
    VetContestation,
};
use super::svg_charts::{escape_xml, format_ms, short_path};
use super::telemetry_join::extract_diff_context;
use crate::caseload::CodeAnnotation;
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use std::collections::BTreeMap;
use std::fmt::Write as _;

pub(crate) fn write_matrix_card(out: &mut String, model: &ReportModel) {
    if model.canons.is_empty() {
        return;
    }
    let docketed_n = model
        .canons
        .iter()
        .filter(|c| c.fate != CanonFate::DocketDismissed)
        .count();
    let active_n = model
        .canons
        .iter()
        .filter(|c| {
            matches!(
                c.fate,
                CanonFate::Fail | CanonFate::AuditPass | CanonFate::Vetted
            )
        })
        .count();
    let contested_n = model
        .canons
        .iter()
        .filter(|c| matches!(c.fate, CanonFate::Fail | CanonFate::AuditPass))
        .count();
    let fail_n = model
        .canons
        .iter()
        .filter(|c| c.fate == CanonFate::Fail)
        .count();
    let dismissed_n = model
        .canons
        .iter()
        .filter(|c| c.fate == CanonFate::DocketDismissed)
        .count();

    let _ = write!(
        out,
        "<section class=\"card\"><div class=\"card-hdr\"><div>\
         <h2>Canon &times; Exhibit Lifecycle Matrix</h2>\
         <p class=\"sub\">Compact view scales cleanly to narrow screens and large PRs; toggle Full Grid for the N&times;M heatmap.</p>\
         </div><div class=\"pill-group\">\
         <button class=\"pill-btn\" data-layout=\"compact\" data-active=\"true\">Compact</button>\
         <button class=\"pill-btn\" data-layout=\"grid\">Full Grid</button>\
         </div></div><div class=\"controls\"><div class=\"pill-group\">\
         <button class=\"pill-btn\" data-filter=\"docketed\" data-active=\"true\">Docketed ({docketed_n})</button>\
         <button class=\"pill-btn\" data-filter=\"active\">Active ({active_n})</button>\
         <button class=\"pill-btn\" data-filter=\"contested\">Contested ({contested_n})</button>\
         <button class=\"pill-btn\" data-filter=\"fail\">Failed ({fail_n})</button>\
         <button class=\"pill-btn\" data-filter=\"dismissed\">Dismissed ({dismissed_n})</button>\
         </div></div><div class=\"tbl-wrap\">"
    );

    write_compact_matrix(out, model);
    write_grid_matrix(out, model);
    out.push_str("</div></section>\n");
}

fn exhibit_vet_style_and_tip(
    ex: &ExhibitEntry,
    thresholds: &StageThresholds,
    base_cls: &str,
) -> (String, String) {
    let mut tip = format!("{} (admit {:.3})", ex.exhibit_path, ex.admissibility_score);
    let Some(scores) = ex.vet_scores.as_ref() else {
        return (base_cls.to_string(), tip);
    };
    let (modifier, label) = if let Some(clearance) = ex.vet_clearance(thresholds) {
        ("pass", clearance.label())
    } else if ex.vet_contestation(thresholds) == Some(VetContestation::UnverifiedException) {
        ("exc", "exception")
    } else {
        ("contested", "contested")
    };
    let _ = write!(tip, " · vet {:.3}", scores.vetting_score);
    if let Some(exc) = scores.exception_claim_score {
        let _ = write!(tip, " · exc {exc:.3}");
    }
    if let Some(present) = scores.construct_present_score {
        let _ = write!(tip, " · present {present:.3}");
    }
    if let Some(exc_sat) = scores.exception_satisfied_score {
        let _ = write!(tip, " · exc_sat {exc_sat:.3}");
    }
    let _ = write!(tip, " ({label})");
    (format!("{base_cls} {base_cls}-{modifier}"), tip)
}

fn write_compact_matrix(out: &mut String, model: &ReportModel) {
    out.push_str(
        "<table id=\"matrix-compact\" class=\"matrix\"><thead><tr>\
         <th>Canon</th><th class=\"num mono\">docket</th><th>admit exhibits</th>\
         <th class=\"num mono\">vet</th><th class=\"num\">Outcome</th></tr></thead><tbody>",
    );
    for c in &model.canons {
        let trial_attr = c
            .audit_summary
            .as_ref()
            .map(|_| format!(" data-trial=\"{}\"", escape_xml(&c.anchor_id)))
            .unwrap_or_default();
        let dk = c
            .docket_score
            .map(|s| format!("{s:.2}"))
            .unwrap_or_else(|| "—".to_string());
        let _ = write!(
            out,
            "<tr class=\"matrix-row\" data-fate=\"{}\"{trial_attr}>\
             <td><div class=\"mono\" style=\"font-weight:600\">{}</div><div class=\"sub mono\">{}</div></td>\
             <td class=\"num mono\">{dk}</td><td><div class=\"ex-pills\">",
            c.fate.as_str(),
            escape_xml(&c.short_name),
            escape_xml(&c.pack)
        );
        let mut excl_count = 0usize;
        for ex in &c.exhibits {
            if ex.admitted {
                let (cls, tip) = exhibit_vet_style_and_tip(ex, &model.thresholds, "ex-pill");
                let _ = write!(
                    out,
                    "<span class=\"{cls} mono\" title=\"{}\">{} {:.2}</span>",
                    escape_xml(&tip),
                    escape_xml(short_path(&ex.exhibit_path)),
                    ex.admissibility_score
                );
            } else {
                excl_count += 1;
            }
        }
        if excl_count > 0 {
            let _ = write!(out, "<span class=\"ex-excl mono\">{excl_count} excl</span>");
        }
        let _ = write!(
            out,
            "</div></td>{}<td class=\"num\">{}</td></tr>",
            vet_cell_html(c),
            fate_badge_html(c, &model.thresholds)
        );
    }
    out.push_str("</tbody></table>");
}

fn write_grid_matrix(out: &mut String, model: &ReportModel) {
    out.push_str(
        "<table id=\"matrix-grid\" class=\"matrix hidden\"><thead><tr>\
         <th>Canon</th><th class=\"num mono\">docket</th>",
    );
    for col in &model.exhibit_columns {
        let _ = write!(
            out,
            "<th class=\"ctr mono\" title=\"{}\">{}</th>",
            escape_xml(col),
            escape_xml(short_path(col))
        );
    }
    out.push_str(
        "<th class=\"num mono\">vet</th><th class=\"num\">Outcome</th></tr></thead><tbody>",
    );
    for c in &model.canons {
        if c.fate == CanonFate::DocketDismissed {
            continue;
        }
        let ex_map: BTreeMap<&str, _> = c
            .exhibits
            .iter()
            .map(|e| (e.exhibit_path.as_str(), e))
            .collect();
        let dk = c
            .docket_score
            .map(|s| format!("{s:.2}"))
            .unwrap_or_else(|| "—".to_string());
        let _ = write!(
            out,
            "<tr class=\"matrix-row\" data-fate=\"{}\">\
             <td><div class=\"mono\" style=\"font-weight:600\">{}</div><div class=\"sub mono\">{}</div></td>\
             <td class=\"num mono\">{dk}</td>",
            c.fate.as_str(),
            escape_xml(&c.short_name),
            escape_xml(&c.pack)
        );
        for col in &model.exhibit_columns {
            match ex_map.get(col.as_str()) {
                Some(ex) if ex.admitted => {
                    let (cls, tip) = exhibit_vet_style_and_tip(ex, &model.thresholds, "cell-hit");
                    let _ = write!(
                        out,
                        "<td class=\"ctr mono\"><span class=\"{cls}\" title=\"{}\">{:.2}</span></td>",
                        escape_xml(&tip),
                        ex.admissibility_score
                    );
                }
                Some(ex) => {
                    let _ = write!(
                        out,
                        "<td class=\"ctr mono sub\">{:.2}</td>",
                        ex.admissibility_score
                    );
                }
                None => out.push_str("<td class=\"ctr sub\">&middot;</td>"),
            }
        }
        let _ = write!(
            out,
            "{}<td class=\"num\">{}</td></tr>",
            vet_cell_html(c),
            fate_badge_html(c, &model.thresholds)
        );
    }
    out.push_str("</tbody></table>");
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
        if let Some(ms) = c.audit_latency_ms {
            let _ = write!(out, "&middot; {}", format_ms(ms));
        }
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

fn vet_cell_html(c: &CanonLifecycle) -> String {
    let Some(direct) = c.vet_score else {
        return "<td class=\"num mono\">—</td>".to_string();
    };
    let mut tip_parts = vec![format!("direct {direct:.3}")];
    if let Some(exc) = c.vet_exception_score {
        tip_parts.push(format!("exc {exc:.3}"));
    }
    let mut sub_parts = Vec::new();
    if let Some(present) = c.vet_construct_present_score {
        tip_parts.push(format!("present {present:.3}"));
        sub_parts.push(format!("pres {present:.2}"));
    }
    if let Some(exc_sat) = c.vet_exception_satisfied_score {
        tip_parts.push(format!("exc_sat {exc_sat:.3}"));
        sub_parts.push(format!("sat {exc_sat:.2}"));
    }
    let title_attr = if tip_parts.len() > 1 {
        format!(" title=\"{}\"", escape_xml(&tip_parts.join(" · ")))
    } else {
        String::new()
    };
    if sub_parts.is_empty() {
        format!("<td class=\"num mono\"{title_attr}>{direct:.2}</td>")
    } else {
        format!(
            "<td class=\"num mono\"{title_attr}><div>{direct:.2}</div><div class=\"sub mono\">{}</div></td>",
            sub_parts.join(" · ")
        )
    }
}

fn fate_badge_html(c: &CanonLifecycle, thresholds: &StageThresholds) -> String {
    match c.fate {
        CanonFate::Fail => format!(
            "<span class=\"badge badge-fail mono\">FAIL {:.2}</span>",
            c.audit_score.unwrap_or(0.0)
        ),
        CanonFate::AuditPass => format!(
            "<span class=\"badge badge-pass mono\">PASS {:.2}</span>",
            c.audit_score.unwrap_or(1.0)
        ),
        CanonFate::Vetted => {
            let label = c
                .vet_clearance(thresholds)
                .map(VetClearance::label)
                .unwrap_or("vetted");
            format!("<span class=\"badge badge-pass mono\">{label}</span>")
        }
        CanonFate::AdmitExcluded => {
            "<span class=\"badge badge-muted mono\">0 exhibits</span>".to_string()
        }
        CanonFate::DocketDismissed => {
            "<span class=\"badge badge-muted mono\">dismissed</span>".to_string()
        }
        CanonFate::Pending => "<span class=\"badge badge-muted mono\">pending</span>".to_string(),
    }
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
