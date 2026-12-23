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

//! HTML Canon × Exhibit Lifecycle Matrix and fate/vet badge helpers.

use super::model::{
    CanonFate, CanonLifecycle, ExhibitEntry, ReportModel, StageThresholds, VetClearance,
    VetContestation,
};
use super::svg_charts::{escape_xml, short_path};
use std::collections::BTreeMap;
use std::fmt::Write as _;

pub(crate) fn write_matrix_card(out: &mut String, model: &ReportModel) {
    if model.canons.is_empty() {
        return;
    }
    let docketed_n = model
        .canons
        .iter()
        .filter(|c| {
            !matches!(
                c.fate,
                CanonFate::DocketDismissed | CanonFate::ClassifyPruned
            )
        })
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
    let pruned_n = model
        .canons
        .iter()
        .filter(|c| c.fate == CanonFate::ClassifyPruned)
        .count();
    let pruned_btn = if pruned_n > 0 {
        format!("<button class=\"pill-btn\" data-filter=\"pruned\">Pruned ({pruned_n})</button>")
    } else {
        String::new()
    };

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
         {pruned_btn}\
         </div></div><div class=\"tbl-wrap\">"
    );

    write_compact_matrix(out, model);
    write_grid_matrix(out, model);
    out.push_str("</div></section>\n");
}

fn append_chunk_tip(tip: &mut String, ex: &ExhibitEntry) {
    if ex.chunks.is_empty() {
        return;
    }
    let peak_idx = ex.peak_chunk_index();
    let total = ex
        .chunks
        .first()
        .map_or(ex.chunks.len(), |ch| ch.total_chunks);
    let _ = write!(tip, " · max of {total} chunks: ");
    for (i, ch) in ex.chunks.iter().enumerate() {
        if i > 0 {
            tip.push_str(", ");
        }
        let _ = write!(tip, "#{}", ch.chunk_index);
        if let (Some(s), Some(e)) = (ch.start_line, ch.end_line) {
            let _ = write!(tip, " L{s}-L{e}");
        }
        let peak = if peak_idx == Some(ch.chunk_index) {
            "*"
        } else {
            ""
        };
        let _ = write!(tip, " {:.3}{peak}", ch.admissibility_score);
    }
}

fn chunk_badge_html(ex: &ExhibitEntry) -> String {
    if ex.chunks.is_empty() {
        return String::new();
    }
    let total = ex
        .chunks
        .first()
        .map_or(ex.chunks.len(), |ch| ch.total_chunks);
    format!("<span class=\"ex-chunks\">{total}ch</span>")
}

fn exhibit_vet_style_and_tip(
    ex: &ExhibitEntry,
    thresholds: &StageThresholds,
    base_cls: &str,
) -> (String, String) {
    let mut tip = format!("{} (admit {:.3}", ex.exhibit_path, ex.admissibility_score);
    append_chunk_tip(&mut tip, ex);
    tip.push(')');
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
                let chunk_badge = chunk_badge_html(ex);
                let _ = write!(
                    out,
                    "<span class=\"{cls} mono\" title=\"{}\">{} {:.2}{chunk_badge}</span>",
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
        if matches!(
            c.fate,
            CanonFate::DocketDismissed | CanonFate::ClassifyPruned
        ) {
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
                    let chunk_badge = chunk_badge_html(ex);
                    let _ = write!(
                        out,
                        "<td class=\"ctr mono\"><span class=\"{cls}\" title=\"{}\">{:.2}{chunk_badge}</span></td>",
                        escape_xml(&tip),
                        ex.admissibility_score
                    );
                }
                Some(ex) => {
                    let title_attr = if ex.chunks.is_empty() {
                        String::new()
                    } else {
                        let mut tip =
                            format!("{} (admit {:.3}", ex.exhibit_path, ex.admissibility_score);
                        append_chunk_tip(&mut tip, ex);
                        tip.push(')');
                        format!(" title=\"{}\"", escape_xml(&tip))
                    };
                    let _ = write!(
                        out,
                        "<td class=\"ctr mono sub\"{title_attr}>{:.2}</td>",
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
    if let Some(diff_trig) = c.vet_diff_triggered_score {
        tip_parts.push(format!("diff {diff_trig:.3}"));
        sub_parts.push(format!("diff {diff_trig:.2}"));
    }
    if let Some(ev_suff) = c.vet_evidence_sufficient_score {
        tip_parts.push(format!("evidence {ev_suff:.3}"));
    }
    if let Some(revet) = c.vet_revet_outcome {
        tip_parts.push(format!("re-vet {}", revet.as_str()));
        sub_parts.push(format!("re-vet {}", revet.as_str()));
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

pub(super) fn fate_badge_html(c: &CanonLifecycle, thresholds: &StageThresholds) -> String {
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
        CanonFate::ClassifyPruned => {
            "<span class=\"badge badge-muted mono\">classify pruned</span>".to_string()
        }
        CanonFate::Pending => "<span class=\"badge badge-muted mono\">pending</span>".to_string(),
    }
}
