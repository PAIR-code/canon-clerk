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

//! Pure Rust inline SVG score polarization emitter plus XML/formatting helpers.

use super::model::{CanonLifecycle, ReportModel, VetClearance};
use crate::caseload::VerdictStatus;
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
const MAX_DOT_JITTER_Y: f64 = 12.0;

struct ScoreDot {
    sort_key: (String, String),
    score: f64,
    color: &'static str,
    opacity: &'static str,
    radius: f64,
    tip: String,
    trial_anchor: Option<String>,
}

struct PolarizationRow {
    name: &'static str,
    sub: String,
    thresh: f64,
    left_label: &'static str,
    right_label: &'static str,
    dots: Vec<ScoreDot>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VetJointOutcome {
    Pass(VetClearance),
    Exception,
    Active,
}

impl VetJointOutcome {
    const fn color(self) -> &'static str {
        match self {
            Self::Pass(_) => "var(--success)",
            Self::Exception => "var(--warning)",
            Self::Active => "var(--chart-1)",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Pass(clearance) => clearance.label(),
            Self::Exception => "exception",
            Self::Active => "contested",
        }
    }
}

fn classify_vet_outcome(canon: &CanonLifecycle, model: &ReportModel) -> VetJointOutcome {
    if let Some(clearance) = canon.vet_clearance(&model.thresholds) {
        return VetJointOutcome::Pass(clearance);
    }
    if canon
        .vet_score
        .is_some_and(|direct| direct >= model.thresholds.vet)
        && canon
            .vet_exception_score
            .is_some_and(|exc| exc >= model.thresholds.vet_exception)
    {
        return VetJointOutcome::Exception;
    }
    VetJointOutcome::Active
}

/// Emits a pure inline `<svg>` multi-stage score polarization strip plot with threshold lines and polarity labels.
pub(crate) fn render_polarization_svg(model: &ReportModel) -> String {
    let rows = collect_polarization_rows(model);
    if rows.is_empty() {
        return "<p class=\"sub\">No heuristic stage scores present in this Caseload.</p>"
            .to_string();
    }
    let width = 540.0_f64;
    let pad_l = 96.0_f64;
    let pad_r = 18.0_f64;
    let pad_t = 16.0_f64;
    let pad_b = 32.0_f64;
    let row_h = 62.0_f64;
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

    for (ri, row) in rows.iter().enumerate() {
        write_polarization_row(&mut svg, row, ri, pad_l, plot_w, pad_t, row_h);
    }

    svg.push_str("</svg>");
    svg
}

fn write_polarization_row(
    svg: &mut String,
    row: &PolarizationRow,
    ri: usize,
    pad_l: f64,
    plot_w: f64,
    pad_t: f64,
    row_h: f64,
) {
    let sx = |v: f64| (pad_l + TRACK_INSET_X) + v.clamp(0.0, 1.0) * (plot_w - 2.0 * TRACK_INSET_X);
    let top = pad_t + (ri as f64) * row_h;
    let track_y = top + 14.0;
    let track_h = 42.0;
    let cy = track_y + track_h / 2.0;
    let _ = write!(
        svg,
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"start\" fill=\"var(--muted)\" opacity=\"0.85\" font-size=\"9.5\" font-family=\"ui-monospace,monospace\">\u{2190} {}</text>",
        pad_l + 2.0,
        top + 10.5,
        row.left_label
    );
    let _ = write!(
        svg,
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"var(--muted)\" opacity=\"0.85\" font-size=\"9.5\" font-family=\"ui-monospace,monospace\">{} \u{2192}</text>",
        pad_l + plot_w - 2.0,
        top + 10.5,
        row.right_label
    );
    let _ = write!(
        svg,
        "<rect x=\"{pad_l:.1}\" y=\"{track_y:.1}\" width=\"{plot_w:.1}\" height=\"{track_h:.1}\" rx=\"6\" fill=\"var(--bg)\" opacity=\"0.65\" />"
    );
    let bx1 = sx((row.thresh - 0.08).max(0.0));
    let bx2 = sx((row.thresh + 0.08).min(1.0));
    let _ = write!(
        svg,
        "<rect x=\"{bx1:.1}\" y=\"{track_y:.1}\" width=\"{:.1}\" height=\"{track_h:.1}\" fill=\"var(--warning)\" opacity=\"0.12\" />",
        bx2 - bx1
    );
    let tx = sx(row.thresh);
    let _ = write!(
        svg,
        "<line x1=\"{tx:.1}\" y1=\"{:.1}\" x2=\"{tx:.1}\" y2=\"{:.1}\" stroke=\"var(--warning)\" stroke-width=\"1.5\" stroke-dasharray=\"4,3\" />",
        track_y - 2.0,
        track_y + track_h + 2.0
    );
    let _ = write!(
        svg,
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"var(--fg)\" font-size=\"11.5\" font-weight=\"600\" font-family=\"ui-monospace,monospace\">{}</text>",
        pad_l - 8.0,
        cy - 2.0,
        row.name
    );
    let _ = write!(
        svg,
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"var(--muted)\" font-size=\"10\" font-family=\"ui-monospace,monospace\">{}</text>",
        pad_l - 8.0,
        cy + 11.0,
        row.sub
    );

    let n = row.dots.len();
    for (pi, dot) in row.dots.iter().enumerate() {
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

fn collect_polarization_rows(model: &ReportModel) -> Vec<PolarizationRow> {
    let mut rows = Vec::new();
    push_docket_admit_rows(model, &mut rows);
    push_vet_rows(model, &mut rows);
    push_audit_row(model, &mut rows);
    for row in &mut rows {
        row.dots.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
    }
    rows
}

fn push_docket_admit_rows(model: &ReportModel, rows: &mut Vec<PolarizationRow>) {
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
    push_non_empty_row(
        rows,
        "docket",
        model.thresholds.docket,
        "dismiss",
        "active",
        docket_dots,
    );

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
    push_non_empty_row(
        rows,
        "admit",
        model.thresholds.admit,
        "exclude",
        "admit",
        admit_dots,
    );
}

fn format_vet_tip(canon: &CanonLifecycle, direct: f64, outcome: VetJointOutcome) -> String {
    let has_aux = canon.vet_exception_score.is_some()
        || canon.vet_construct_present_score.is_some()
        || canon.vet_exception_satisfied_score.is_some();
    if !has_aux {
        return format!("{} — vet {:.3}", canon.short_name, direct);
    }
    let mut tip = format!("{} — vet {:.3}", canon.short_name, direct);
    if let Some(exc) = canon.vet_exception_score {
        let _ = write!(tip, " · exc {exc:.3}");
    }
    if let Some(present) = canon.vet_construct_present_score {
        let _ = write!(tip, " · present {present:.3}");
    }
    if let Some(exc_sat) = canon.vet_exception_satisfied_score {
        let _ = write!(tip, " · exc_sat {exc_sat:.3}");
    }
    let _ = write!(tip, " ({})", outcome.label());
    tip
}

fn vet_gate_dot(
    canon_path: &str,
    score: f64,
    active: bool,
    active_color: &'static str,
    tip: String,
    trial_anchor: Option<String>,
) -> ScoreDot {
    ScoreDot {
        sort_key: (canon_path.to_string(), String::new()),
        score,
        color: if active { active_color } else { "var(--muted)" },
        opacity: if active { "0.9" } else { "0.45" },
        radius: 4.5,
        tip,
        trial_anchor,
    }
}

fn push_non_empty_row(
    rows: &mut Vec<PolarizationRow>,
    name: &'static str,
    thresh: f64,
    left_label: &'static str,
    right_label: &'static str,
    dots: Vec<ScoreDot>,
) {
    if !dots.is_empty() {
        rows.push(PolarizationRow {
            name,
            sub: format!("n={}", dots.len()),
            thresh,
            left_label,
            right_label,
            dots,
        });
    }
}

fn push_vet_rows(model: &ReportModel, rows: &mut Vec<PolarizationRow>) {
    let mut direct_dots = Vec::new();
    let mut exc_dots = Vec::new();
    let mut present_dots = Vec::new();
    let mut exc_sat_dots = Vec::new();
    for c in &model.canons {
        let Some(direct) = c.vet_score else {
            continue;
        };
        let outcome = classify_vet_outcome(c, model);
        let tip = format_vet_tip(c, direct, outcome);
        let anchor = c.audit_summary.as_ref().map(|_| c.anchor_id.clone());
        direct_dots.push(ScoreDot {
            sort_key: (c.canon_path.clone(), String::new()),
            score: direct,
            color: outcome.color(),
            opacity: "0.9",
            radius: 4.5,
            tip: tip.clone(),
            trial_anchor: anchor.clone(),
        });
        if let Some(exc) = c.vet_exception_score {
            exc_dots.push(vet_gate_dot(
                &c.canon_path,
                exc,
                exc >= model.thresholds.vet_exception,
                "var(--warning)",
                tip.clone(),
                anchor.clone(),
            ));
        }
        if let Some(present) = c.vet_construct_present_score {
            present_dots.push(vet_gate_dot(
                &c.canon_path,
                present,
                present < model.thresholds.vet_construct_present,
                "var(--success)",
                tip.clone(),
                anchor.clone(),
            ));
        }
        if let Some(exc_sat) = c.vet_exception_satisfied_score {
            exc_sat_dots.push(vet_gate_dot(
                &c.canon_path,
                exc_sat,
                exc_sat >= model.thresholds.vet_exception_satisfied,
                "var(--success)",
                tip,
                anchor,
            ));
        }
    }
    let multi = !exc_dots.is_empty() || !present_dots.is_empty() || !exc_sat_dots.is_empty();
    let direct_name = if multi { "vet (direct)" } else { "vet" };
    let th = &model.thresholds;
    push_non_empty_row(
        rows,
        direct_name,
        th.vet,
        "contested",
        "compliant",
        direct_dots,
    );
    push_non_empty_row(
        rows,
        "vet (exc)",
        th.vet_exception,
        "none",
        "exception",
        exc_dots,
    );
    push_non_empty_row(
        rows,
        "vet (present)",
        th.vet_construct_present,
        "absent",
        "present",
        present_dots,
    );
    push_non_empty_row(
        rows,
        "vet (exc sat)",
        th.vet_exception_satisfied,
        "unsatisfied",
        "satisfied",
        exc_sat_dots,
    );
}

fn push_audit_row(model: &ReportModel, rows: &mut Vec<PolarizationRow>) {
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
    push_non_empty_row(
        rows,
        "audit",
        model.thresholds.audit,
        "fail",
        "pass",
        audit_dots,
    );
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
            vet_construct_present_score: None,
            vet_exception_satisfied_score: None,
            vetted: None,
            audit_score: None,
            audit_status: None,
            audit_summary: None,
            audit_remediation: None,
            annotations: Vec::new(),
            audit_latency_ms: None,
            audit_total_tokens: None,
        }
    }

    fn extract_circles(svg: &str) -> Vec<(f64, f64, f64, String, String)> {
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
                attr_str("fill"),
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

        // Track bounds: pad_l = 96.0, plot_w = 540 - 96 - 18 = 426.0 => [96.0, 522.0]
        // Inset sx(0.0) = 104.0, sx(1.0) = 514.0
        assert!((circles[0].0 - 104.0).abs() < 0.1);
        assert!((circles[2].0 - 514.0).abs() < 0.1);
        for (cx, _, r, _, _) in &circles {
            assert!(cx - r > 96.0 && cx + r < 522.0);
        }
        assert!(svg.contains("x1=\"104.0\"") && svg.contains("x1=\"514.0\""));
    }

    #[test]
    fn test_polarization_uses_model_stage_thresholds() {
        let mut model = sample_polarization_model();
        model.thresholds = StageThresholds {
            docket: 0.25,
            admit: 0.75,
            vet: 0.70,
            vet_exception: 0.40,
            vet_construct_present: 0.20,
            vet_exception_satisfied: 0.90,
            audit: 0.60,
        };
        let svg = render_polarization_svg(&model);

        // sx(0.25) = 104.0 + 0.25 * 410.0 = 206.5; sx(0.75) = 104.0 + 0.75 * 410.0 = 411.5
        // row 0 threshold y1 = pad_t (16) + 12 = 28.0; row 1 threshold y1 = 16 + 62 + 12 = 90.0
        assert!(
            svg.contains("x1=\"206.5\" y1=\"28.0\" x2=\"206.5\""),
            "docket threshold line should reflect model.thresholds.docket (0.25)"
        );
        assert!(
            svg.contains("x1=\"411.5\" y1=\"90.0\" x2=\"411.5\""),
            "admit threshold line should reflect model.thresholds.admit (0.75)"
        );
    }

    fn dual_vet_sample_model() -> ReportModel {
        let mut pass_canon = sample_canon("builtin:a/pass-rule", "pass-rule", 0.9, Vec::new());
        pass_canon.vet_score = Some(0.95);
        pass_canon.vet_exception_score = Some(0.05);
        pass_canon.vetted = Some(true);

        let mut exc_canon = sample_canon("builtin:b/exc-rule", "exc-rule", 0.9, Vec::new());
        exc_canon.vet_score = Some(0.914);
        exc_canon.vet_exception_score = Some(0.880);
        exc_canon.vetted = Some(false);
        exc_canon.audit_score = Some(0.92);
        exc_canon.audit_status = Some(VerdictStatus::Pass);

        let mut contested_canon = sample_canon("builtin:c/fail-rule", "fail-rule", 0.9, Vec::new());
        contested_canon.vet_score = Some(0.30);
        contested_canon.vet_exception_score = Some(0.85);
        contested_canon.vetted = Some(false);
        contested_canon.audit_score = Some(0.15);
        contested_canon.audit_status = Some(VerdictStatus::Fail);

        ReportModel {
            pr_title: None,
            verdict_status: Some(VerdictStatus::Fail),
            verdict_summary: None,
            exhibit_columns: Vec::new(),
            diff_patches: BTreeMap::new(),
            modified_files: 1,
            thresholds: StageThresholds::default(),
            funnel: FunnelCounts::default(),
            canons: vec![pass_canon, exc_canon, contested_canon],
            telemetry: None,
        }
    }

    #[test]
    fn test_polarization_renders_dual_vet_rows_and_polarity_labels() {
        let svg = render_polarization_svg(&dual_vet_sample_model());

        assert!(svg.contains(">vet (direct)</text>"));
        assert!(svg.contains(">vet (exc)</text>"));
        for label in [
            "\u{2190} dismiss",
            "active \u{2192}",
            "\u{2190} contested",
            "compliant \u{2192}",
            "\u{2190} none",
            "exception \u{2192}",
            "\u{2190} fail",
            "pass \u{2192}",
        ] {
            assert!(svg.contains(label), "missing polarity label: {label}");
        }
    }

    #[test]
    fn test_polarization_colors_vet_direct_and_vet_exc_with_dual_tooltips() {
        let svg = render_polarization_svg(&dual_vet_sample_model());
        let circles = extract_circles(&svg);
        assert_eq!(circles.len(), 11);

        let vet_direct = &circles[3..6];
        let vet_exc = &circles[6..9];
        assert_eq!(
            [&vet_direct[0].4, &vet_direct[1].4, &vet_direct[2].4],
            [
                &"var(--success)".to_string(),
                &"var(--warning)".to_string(),
                &"var(--chart-1)".to_string()
            ]
        );
        // vet (exc) uses muted gray below threshold (< 0.50) and amber at/above threshold (>= 0.50).
        assert_eq!(
            [&vet_exc[0].4, &vet_exc[1].4, &vet_exc[2].4],
            [
                &"var(--muted)".to_string(),
                &"var(--warning)".to_string(),
                &"var(--warning)".to_string()
            ]
        );
        assert_eq!(
            vet_direct[1].3,
            "exc-rule — vet 0.914 · exc 0.880 (exception)"
        );
        assert_eq!(vet_exc[1].3, vet_direct[1].3);
    }

    #[test]
    fn test_polarization_keeps_single_vet_row_when_no_exception_scores() {
        let mut canon = sample_canon("builtin:a/direct-only", "direct-only", 0.9, Vec::new());
        canon.vet_score = Some(0.85);
        canon.vet_exception_score = None;
        canon.vetted = Some(true);

        let model = ReportModel {
            pr_title: None,
            verdict_status: None,
            verdict_summary: None,
            exhibit_columns: Vec::new(),
            diff_patches: BTreeMap::new(),
            modified_files: 1,
            thresholds: StageThresholds::default(),
            funnel: FunnelCounts::default(),
            canons: vec![canon],
            telemetry: None,
        };

        let svg = render_polarization_svg(&model);
        assert!(svg.contains(">vet</text>"));
        assert!(!svg.contains("vet (direct)"));
        assert!(!svg.contains("vet (exc)"));
        assert!(!svg.contains("vet (present)"));
        assert!(!svg.contains("vet (exc sat)"));
    }

    fn multi_gate_vet_sample_model() -> ReportModel {
        let mut absent_canon =
            sample_canon("builtin:a/absent-rule", "absent-rule", 0.9, Vec::new());
        absent_canon.vet_score = Some(0.103);
        absent_canon.vet_exception_score = Some(0.040);
        absent_canon.vet_construct_present_score = Some(0.080);
        absent_canon.vet_exception_satisfied_score = None;
        absent_canon.vetted = Some(true);

        let mut exc_sat_canon =
            sample_canon("builtin:b/exc-sat-rule", "exc-sat-rule", 0.9, Vec::new());
        exc_sat_canon.vet_score = Some(0.250);
        exc_sat_canon.vet_exception_score = Some(0.850);
        exc_sat_canon.vet_construct_present_score = Some(0.920);
        exc_sat_canon.vet_exception_satisfied_score = Some(0.960);
        exc_sat_canon.vetted = Some(true);

        let mut contested_canon = sample_canon(
            "builtin:c/contested-rule",
            "contested-rule",
            0.9,
            Vec::new(),
        );
        contested_canon.vet_score = Some(0.300);
        contested_canon.vet_exception_score = Some(0.820);
        contested_canon.vet_construct_present_score = Some(0.910);
        contested_canon.vet_exception_satisfied_score = Some(0.420);
        contested_canon.vetted = Some(false);
        contested_canon.audit_score = Some(0.15);
        contested_canon.audit_status = Some(VerdictStatus::Fail);

        ReportModel {
            pr_title: None,
            verdict_status: Some(VerdictStatus::Fail),
            verdict_summary: None,
            exhibit_columns: Vec::new(),
            diff_patches: BTreeMap::new(),
            modified_files: 1,
            thresholds: StageThresholds::default(),
            funnel: FunnelCounts::default(),
            canons: vec![absent_canon, exc_sat_canon, contested_canon],
            telemetry: None,
        }
    }

    #[test]
    fn test_polarization_renders_construct_present_and_exc_sat_row_labels() {
        let svg = render_polarization_svg(&multi_gate_vet_sample_model());
        for expected in [
            ">vet (direct)</text>",
            ">vet (exc)</text>",
            ">vet (present)</text>",
            ">vet (exc sat)</text>",
            "\u{2190} absent",
            "present \u{2192}",
            "\u{2190} unsatisfied",
            "satisfied \u{2192}",
        ] {
            assert!(
                svg.contains(expected),
                "missing expected fragment: {expected}"
            );
        }
    }

    #[test]
    fn test_polarization_colors_and_tooltips_for_construct_present_and_exc_sat() {
        let svg = render_polarization_svg(&multi_gate_vet_sample_model());
        // 3 docket + 3 vet (direct) + 3 vet (exc) + 3 vet (present) + 2 vet (exc sat) + 1 audit = 15
        let circles = extract_circles(&svg);
        assert_eq!(circles.len(), 15);

        let vet_direct = &circles[3..6];
        let vet_present = &circles[9..12];
        let vet_exc_sat = &circles[12..14];

        assert_eq!(
            [&vet_direct[0].4, &vet_direct[1].4, &vet_direct[2].4],
            [
                &"var(--success)".to_string(),
                &"var(--success)".to_string(),
                &"var(--chart-1)".to_string()
            ]
        );
        assert_eq!(
            vet_direct[0].3,
            "absent-rule — vet 0.103 · exc 0.040 · present 0.080 (vetted · absent)"
        );
        assert_eq!(
            vet_direct[1].3,
            "exc-sat-rule — vet 0.250 · exc 0.850 · present 0.920 · exc_sat 0.960 (vetted · exc sat)"
        );
        assert_eq!(
            vet_direct[2].3,
            "contested-rule — vet 0.300 · exc 0.820 · present 0.910 · exc_sat 0.420 (contested)"
        );
        assert_eq!(
            [&vet_present[0].4, &vet_present[1].4, &vet_present[2].4],
            [
                &"var(--success)".to_string(),
                &"var(--muted)".to_string(),
                &"var(--muted)".to_string()
            ]
        );
        assert_eq!(
            [&vet_exc_sat[0].4, &vet_exc_sat[1].4],
            [&"var(--success)".to_string(), &"var(--muted)".to_string()]
        );
        assert!(vet_exc_sat[0].3.starts_with("exc-sat-rule"));
        assert!(vet_exc_sat[1].3.starts_with("contested-rule"));
    }
}
