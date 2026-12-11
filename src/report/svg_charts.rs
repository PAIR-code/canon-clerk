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

//! Pure Rust inline SVG polarization and telemetry waterfall emitters plus XML/formatting helpers.

use super::model::ReportModel;
use super::telemetry_join::TelemetrySummary;
use crate::caseload::VerdictStatus;
use crate::telemetry::PipelineStage;
use std::fmt::Write as _;

/// Escapes special HTML/XML characters for safe text and attribute interpolation.
pub(crate) fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn format_ms(ms: u64) -> String {
    if ms >= 1000 {
        format!("{:.2}s", ms as f64 / 1000.0)
    } else {
        format!("{ms}ms")
    }
}

pub(crate) fn short_path(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

const TRACK_INSET_X: f64 = 8.0;
const MAX_DOT_JITTER_Y: f64 = 14.0;

struct ScoreDot {
    sort_key: (String, String),
    score: f64,
    color: &'static str,
    opacity: &'static str,
    radius: f64,
    tip: String,
    trial_anchor: Option<String>,
}

/// Emits a pure inline `<svg>` 4-stage score polarization strip plot with threshold lines.
pub(crate) fn render_polarization_svg(model: &ReportModel) -> String {
    let rows = collect_polarization_rows(model);
    if rows.is_empty() {
        return "<p class=\"sub\">No heuristic stage scores present in this Caseload.</p>"
            .to_string();
    }
    let width = 540.0_f64;
    let pad_l = 78.0_f64;
    let pad_r = 18.0_f64;
    let pad_t = 16.0_f64;
    let pad_b = 32.0_f64;
    let row_h = 56.0_f64;
    let height = pad_t + pad_b + (rows.len() as f64) * row_h;
    let plot_w = width - pad_l - pad_r;
    let sx = |v: f64| (pad_l + TRACK_INSET_X) + v.clamp(0.0, 1.0) * (plot_w - 2.0 * TRACK_INSET_X);

    let mut svg = format!(
        "<svg viewBox=\"0 0 {width:.0} {height:.0}\" role=\"img\" aria-label=\"Score Polarization\">"
    );
    for tick in [0.0_f64, 0.25, 0.50, 0.75, 1.0] {
        let x = sx(tick);
        let dash = if tick == 0.0 || tick == 1.0 {
            ""
        } else {
            " stroke-dasharray=\"2,3\""
        };
        let _ = write!(
            svg,
            "<line x1=\"{x:.1}\" y1=\"{pad_t:.1}\" x2=\"{x:.1}\" y2=\"{:.1}\" stroke=\"var(--border)\" stroke-width=\"1\"{dash} />",
            height - pad_b
        );
        let _ = write!(
            svg,
            "<text x=\"{x:.1}\" y=\"{:.1}\" text-anchor=\"middle\" fill=\"var(--muted)\" font-size=\"10.5\" font-family=\"ui-monospace,monospace\">{tick:.2}</text>",
            height - 11.0
        );
    }

    for (ri, (name, sub, thresh, dots)) in rows.iter().enumerate() {
        let top = pad_t + (ri as f64) * row_h;
        let cy = top + row_h / 2.0;
        let _ = write!(
            svg,
            "<rect x=\"{pad_l:.1}\" y=\"{:.1}\" width=\"{plot_w:.1}\" height=\"{:.1}\" rx=\"6\" fill=\"var(--bg)\" opacity=\"0.65\" />",
            top + 5.0,
            row_h - 10.0
        );
        let bx1 = sx((thresh - 0.08).max(0.0));
        let bx2 = sx((thresh + 0.08).min(1.0));
        let _ = write!(
            svg,
            "<rect x=\"{bx1:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" fill=\"var(--warning)\" opacity=\"0.12\" />",
            top + 5.0,
            bx2 - bx1,
            row_h - 10.0
        );
        let tx = sx(*thresh);
        let _ = write!(
            svg,
            "<line x1=\"{tx:.1}\" y1=\"{:.1}\" x2=\"{tx:.1}\" y2=\"{:.1}\" stroke=\"var(--warning)\" stroke-width=\"1.5\" stroke-dasharray=\"4,3\" />",
            top + 3.0,
            top + row_h - 3.0
        );
        let _ = write!(
            svg,
            "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"var(--fg)\" font-size=\"11.5\" font-weight=\"600\" font-family=\"ui-monospace,monospace\">{name}</text>",
            pad_l - 8.0,
            cy - 2.0
        );
        let _ = write!(
            svg,
            "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"var(--muted)\" font-size=\"10\" font-family=\"ui-monospace,monospace\">{sub}</text>",
            pad_l - 8.0,
            cy + 11.0
        );

        let n = dots.len();
        for (pi, dot) in dots.iter().enumerate() {
            let jitter = if n <= 1 {
                0.0
            } else {
                -MAX_DOT_JITTER_Y + (pi as f64 / (n - 1) as f64) * (2.0 * MAX_DOT_JITTER_Y)
            };
            let x = sx(dot.score);
            let y = cy + jitter;
            let tip = escape_xml(&dot.tip);
            let trial_attr = dot
                .trial_anchor
                .as_deref()
                .map(|a| format!(" data-trial=\"{}\"", escape_xml(a)))
                .unwrap_or_default();
            let _ = write!(
                svg,
                "<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"{:.1}\" fill=\"{}\" opacity=\"{}\" stroke=\"var(--card)\" stroke-width=\"0.8\" class=\"dot-node\" data-tip=\"{tip}\"{trial_attr} />",
                dot.radius, dot.color, dot.opacity
            );
        }
    }

    svg.push_str("</svg>");
    svg
}

fn collect_polarization_rows(
    model: &ReportModel,
) -> Vec<(&'static str, String, f64, Vec<ScoreDot>)> {
    let mut rows = Vec::new();
    push_docket_admit_rows(model, &mut rows);
    push_vet_audit_rows(model, &mut rows);
    for (_, _, _, dots) in &mut rows {
        dots.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
    }
    rows
}

fn push_docket_admit_rows(
    model: &ReportModel,
    rows: &mut Vec<(&'static str, String, f64, Vec<ScoreDot>)>,
) {
    let docket_dots: Vec<ScoreDot> = model
        .canons
        .iter()
        .filter_map(|c| {
            let s = c.docket_score?;
            Some(ScoreDot {
                sort_key: (c.canon_path.clone(), String::new()),
                score: s,
                color: if c.docketed {
                    "var(--chart-1)"
                } else {
                    "var(--muted)"
                },
                opacity: if c.docketed { "0.85" } else { "0.45" },
                radius: 3.5,
                tip: format!("{} — docket {:.3}", c.short_name, s),
                trial_anchor: c.audit_summary.as_ref().map(|_| c.anchor_id.clone()),
            })
        })
        .collect();
    if !docket_dots.is_empty() {
        rows.push((
            "docket",
            format!("n={}", docket_dots.len()),
            model.thresholds.docket,
            docket_dots,
        ));
    }

    let admit_dots: Vec<ScoreDot> = model
        .canons
        .iter()
        .flat_map(|c| {
            c.exhibits.iter().map(move |e| ScoreDot {
                sort_key: (c.canon_path.clone(), e.exhibit_path.clone()),
                score: e.admissibility_score,
                color: if e.admitted {
                    "var(--chart-1)"
                } else {
                    "var(--muted)"
                },
                opacity: if e.admitted { "0.85" } else { "0.45" },
                radius: 3.5,
                tip: format!(
                    "{} x {} — admit {:.3}",
                    c.short_name,
                    short_path(&e.exhibit_path),
                    e.admissibility_score
                ),
                trial_anchor: c.audit_summary.as_ref().map(|_| c.anchor_id.clone()),
            })
        })
        .collect();
    if !admit_dots.is_empty() {
        rows.push((
            "admit",
            format!("n={}", admit_dots.len()),
            model.thresholds.admit,
            admit_dots,
        ));
    }
}

fn push_vet_audit_rows(
    model: &ReportModel,
    rows: &mut Vec<(&'static str, String, f64, Vec<ScoreDot>)>,
) {
    let vet_dots: Vec<ScoreDot> = model
        .canons
        .iter()
        .filter_map(|c| {
            let s = c.vet_score?;
            let is_vetted = c.vetted == Some(true);
            Some(ScoreDot {
                sort_key: (c.canon_path.clone(), String::new()),
                score: s,
                color: if is_vetted {
                    "var(--success)"
                } else {
                    "var(--chart-1)"
                },
                opacity: "0.9",
                radius: 4.5,
                tip: format!("{} — vet {:.3}", c.short_name, s),
                trial_anchor: c.audit_summary.as_ref().map(|_| c.anchor_id.clone()),
            })
        })
        .collect();
    if !vet_dots.is_empty() {
        rows.push((
            "vet",
            format!("n={}", vet_dots.len()),
            model.thresholds.vet,
            vet_dots,
        ));
    }

    let audit_dots: Vec<ScoreDot> = model
        .canons
        .iter()
        .filter_map(|c| {
            let s = c.audit_score?;
            let is_fail = c.audit_status == Some(VerdictStatus::Fail);
            Some(ScoreDot {
                sort_key: (c.canon_path.clone(), String::new()),
                score: s,
                color: if is_fail {
                    "var(--error)"
                } else {
                    "var(--success)"
                },
                opacity: "0.95",
                radius: 5.5,
                tip: format!("{} — audit {:.2}", c.short_name, s),
                trial_anchor: Some(c.anchor_id.clone()),
            })
        })
        .collect();
    if !audit_dots.is_empty() {
        rows.push((
            "audit",
            format!("n={}", audit_dots.len()),
            model.thresholds.audit,
            audit_dots,
        ));
    }
}

/// Emits a pure inline `<svg>` stage execution latency & token waterfall from `--telemetry`.
pub(crate) fn render_waterfall_svg(telemetry: &TelemetrySummary) -> String {
    let stages: Vec<_> = telemetry
        .stages
        .iter()
        .filter(|s| s.stage != PipelineStage::Configure || s.duration_ms > 0)
        .collect();
    if stages.is_empty() {
        return "<p class=\"sub\">No stage timings recorded in telemetry log.</p>".to_string();
    }
    let width = 540.0_f64;
    let pad_l = 78.0_f64;
    let pad_r = 98.0_f64;
    let pad_t = 16.0_f64;
    let pad_b = 32.0_f64;
    let row_h = 34.0_f64;
    let height = pad_t + pad_b + (stages.len() as f64) * row_h;
    let plot_w = width - pad_l - pad_r;
    let total_ms = telemetry.total_duration_ms.max(1) as f64;
    let sx = |ms: u64| pad_l + (ms as f64 / total_ms).min(1.0) * plot_w;

    let mut svg = format!(
        "<svg viewBox=\"0 0 {width:.0} {height:.0}\" role=\"img\" aria-label=\"Execution Waterfall\">"
    );
    for frac in [0.0_f64, 0.25, 0.50, 0.75, 1.0] {
        let x = pad_l + frac * plot_w;
        let dash = if frac == 0.0 {
            ""
        } else {
            " stroke-dasharray=\"2,3\""
        };
        let _ = write!(
            svg,
            "<line x1=\"{x:.1}\" y1=\"{pad_t:.1}\" x2=\"{x:.1}\" y2=\"{:.1}\" stroke=\"var(--border)\" stroke-width=\"1\"{dash} />",
            height - pad_b
        );
        let tick_ms = (frac * total_ms) as u64;
        let _ = write!(
            svg,
            "<text x=\"{x:.1}\" y=\"{:.1}\" text-anchor=\"middle\" fill=\"var(--muted)\" font-size=\"10.5\" font-family=\"ui-monospace,monospace\">{}</text>",
            height - 11.0,
            format_ms(tick_ms)
        );
    }

    for (idx, st) in stages.iter().enumerate() {
        let y = pad_t + (idx as f64) * row_h + 5.0;
        let bh = row_h - 10.0;
        let x = sx(st.start_offset_ms);
        let w = (sx(st.start_offset_ms.saturating_add(st.duration_ms)) - x).max(4.0);
        let tip = escape_xml(&format!(
            "{}: {} · {} call(s) · prompt {} · output {}",
            st.stage.as_str(),
            format_ms(st.duration_ms),
            st.call_count,
            st.prompt_tokens,
            st.completion_tokens
        ));
        let _ = write!(
            svg,
            "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"var(--fg)\" font-size=\"11.5\" font-weight=\"600\" font-family=\"ui-monospace,monospace\">{}</text>",
            pad_l - 8.0,
            y + bh / 2.0 + 4.0,
            st.stage.as_str()
        );
        let _ = write!(
            svg,
            "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{w:.1}\" height=\"{bh:.1}\" rx=\"4\" fill=\"var(--muted)\" opacity=\"0.65\" class=\"wf-bar\" data-tip=\"{tip}\" />"
        );
        let tok = if st.total_tokens > 0 {
            format!("{:.1}k tok", st.total_tokens as f64 / 1000.0)
        } else {
            "0 tok".to_string()
        };
        let _ = write!(
            svg,
            "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"var(--muted)\" font-size=\"10.5\" font-family=\"ui-monospace,monospace\">{} · {tok}</text>",
            width - 6.0,
            y + bh / 2.0 + 4.0,
            format_ms(st.duration_ms)
        );
    }

    svg.push_str("</svg>");
    svg
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::model::{
        CanonFate, CanonLifecycle, ExhibitEntry, FunnelCounts, StageThresholds,
    };
    use std::collections::BTreeMap;

    fn sample_canon(
        path: &str,
        short: &str,
        docket_score: f64,
        exhibits: Vec<ExhibitEntry>,
    ) -> CanonLifecycle {
        CanonLifecycle {
            canon_path: path.to_string(),
            short_name: short.to_string(),
            pack: "test".to_string(),
            anchor_id: short.to_string(),
            fate: CanonFate::DocketDismissed,
            docket_score: Some(docket_score),
            docketed: docket_score >= 0.50,
            exhibits,
            vet_score: None,
            vet_exception_score: None,
            vetted: None,
            audit_score: None,
            audit_status: None,
            audit_summary: None,
            annotations: Vec::new(),
            audit_latency_ms: None,
            audit_total_tokens: None,
        }
    }

    fn extract_circles(svg: &str) -> Vec<(f64, f64, f64, String)> {
        let mut out = Vec::new();
        let mut rest = svg;
        while let Some(idx) = rest.find("<circle ") {
            rest = &rest[idx + 8..];
            let end = rest.find("/>").expect("closing circle");
            let tag = &rest[..end];
            let attr_str = |name: &str| -> String {
                let needle = format!("{name}=\"");
                let start = tag.find(&needle).expect("circle attr") + needle.len();
                let val_end = tag[start..].find('"').expect("closing quote") + start;
                tag[start..val_end].to_string()
            };
            out.push((
                attr_str("cx").parse::<f64>().expect("cx"),
                attr_str("cy").parse::<f64>().expect("cy"),
                attr_str("r").parse::<f64>().expect("r"),
                attr_str("data-tip"),
            ));
            rest = &rest[end + 2..];
        }
        out
    }

    fn sample_polarization_model() -> ReportModel {
        ReportModel {
            pr_title: None,
            verdict_status: None,
            verdict_summary: None,
            exhibit_columns: vec!["src/a.rs".to_string(), "src/b.rs".to_string()],
            diff_patches: BTreeMap::new(),
            modified_files: 2,
            thresholds: StageThresholds::default(),
            funnel: FunnelCounts::default(),
            canons: vec![
                // Intentionally unsorted by canon_path (descending score order)
                sample_canon(
                    "builtin:z/rule-z",
                    "rule-z",
                    1.0,
                    vec![
                        ExhibitEntry {
                            exhibit_path: "src/b.rs".to_string(),
                            admissibility_score: 1.0,
                            admitted: true,
                        },
                        ExhibitEntry {
                            exhibit_path: "src/a.rs".to_string(),
                            admissibility_score: 0.0,
                            admitted: false,
                        },
                    ],
                ),
                sample_canon("builtin:m/rule-m", "rule-m", 0.5, Vec::new()),
                sample_canon("builtin:a/rule-a", "rule-a", 0.0, Vec::new()),
            ],
            telemetry: None,
        }
    }

    #[test]
    fn test_polarization_uses_deterministic_alphabetical_y() {
        let svg = render_polarization_svg(&sample_polarization_model());
        let circles = extract_circles(&svg);
        assert_eq!(circles.len(), 5);

        let docket = &circles[0..3];
        assert!(docket[0].3.starts_with("rule-a"));
        assert!(docket[1].3.starts_with("rule-m"));
        assert!(docket[2].3.starts_with("rule-z"));
        assert!(docket[0].1 < docket[1].1 && docket[1].1 < docket[2].1);

        let admit = &circles[3..5];
        assert!(admit[0].3.contains("a.rs"));
        assert!(admit[1].3.contains("b.rs"));
        assert!(admit[0].1 < admit[1].1);
    }

    #[test]
    fn test_polarization_insets_track_bounds_for_extreme_scores() {
        let svg = render_polarization_svg(&sample_polarization_model());
        let circles = extract_circles(&svg);

        // Track bounds: pad_l = 78.0, plot_w = 540 - 78 - 18 = 444.0 => [78.0, 522.0]
        // Inset sx(0.0) = 86.0, sx(1.0) = 514.0
        assert!((circles[0].0 - 86.0).abs() < 0.1);
        assert!((circles[2].0 - 514.0).abs() < 0.1);
        for (cx, _, r, _) in &circles {
            assert!(cx - r > 78.0 && cx + r < 522.0);
        }
        assert!(svg.contains("x1=\"86.0\"") && svg.contains("x1=\"514.0\""));
    }

    #[test]
    fn test_polarization_uses_model_stage_thresholds() {
        let mut model = sample_polarization_model();
        model.thresholds = StageThresholds {
            docket: 0.25,
            admit: 0.75,
            vet: 0.70,
            vet_exception: 0.40,
            audit: 0.60,
        };
        let svg = render_polarization_svg(&model);

        // sx(0.25) = 86.0 + 0.25 * 428.0 = 193.0; sx(0.75) = 86.0 + 0.75 * 428.0 = 407.0
        assert!(
            svg.contains("x1=\"193.0\" y1=\"19.0\" x2=\"193.0\""),
            "docket threshold line should reflect model.thresholds.docket (0.25)"
        );
        assert!(
            svg.contains("x1=\"407.0\" y1=\"75.0\" x2=\"407.0\""),
            "admit threshold line should reflect model.thresholds.admit (0.75)"
        );
    }
}
