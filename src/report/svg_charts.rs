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

use super::model::ReportModel;
use super::svg_polarization_data::{
    PolarizationRow, PolarizationSection, PolarizationStage, collect_polarization_sections,
};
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

const TRACK_INSET_X: f64 = 10.0;
const MAX_DOT_JITTER_Y: f64 = 12.0;
const SECTION_AXIS_H: f64 = 24.0;
const ROW_H: f64 = 68.0;
const MIN_PAD_L: f64 = 108.0;
const MAX_PAD_L: f64 = 260.0;

struct RowLayout {
    top: f64,
    pad_l: f64,
    plot_w: f64,
}

/// Rendered per-stage score polarization SVG paired with its stage identity and description.
pub(crate) struct RenderedScoreSection {
    pub(crate) stage: PolarizationStage,
    pub(crate) title: &'static str,
    pub(crate) description: String,
    pub(crate) svg: String,
    pub(crate) anomalies: Vec<String>,
}

/// Emits one full-width inline `<svg>` strip plot per populated pipeline stage, guaranteed to be
/// ordered by canonical pipeline stage progression (`classify`, `docket`, `admit`, `vet exhibits`, `vet`, `audit`).
pub(crate) fn render_score_sections(model: &ReportModel) -> Vec<RenderedScoreSection> {
    collect_polarization_sections(model)
        .into_iter()
        .map(|section| {
            let svg = render_single_section_svg(&section);
            RenderedScoreSection {
                stage: section.stage,
                title: section.title,
                description: section.description,
                svg,
                anomalies: section.anomalies,
            }
        })
        .collect()
}

fn render_single_section_svg(section: &PolarizationSection) -> String {
    let width = 720.0_f64;
    let max_name_chars = section
        .rows
        .iter()
        .map(|r| r.name.chars().count())
        .max()
        .unwrap_or(0);
    let pad_l = ((max_name_chars as f64) * 8.0 + 20.0).clamp(MIN_PAD_L, MAX_PAD_L);
    let pad_r = 18.0_f64;
    let pad_t = 6.0_f64;
    let pad_b = 4.0_f64;
    let rows_h = (section.rows.len() as f64) * ROW_H;
    let height = pad_t + rows_h + SECTION_AXIS_H + pad_b;
    let plot_w = width - pad_l - pad_r;
    let sx = |v: f64| (pad_l + TRACK_INSET_X) + v.clamp(0.0, 1.0) * (plot_w - 2.0 * TRACK_INSET_X);

    let mut svg = format!(
        "<svg viewBox=\"0 0 {width:.0} {height:.0}\" role=\"img\" aria-label=\"{}\">",
        section.title
    );
    let grid_top = pad_t + 14.0;
    let grid_bot = pad_t + rows_h - 4.0;
    for tick in [0.0_f64, 0.25, 0.50, 0.75, 1.0] {
        let x = sx(tick);
        let dash = if tick == 0.0 || tick == 1.0 {
            ""
        } else {
            " stroke-dasharray=\"2,3\""
        };
        let _ = write!(
            svg,
            "<line x1=\"{x:.1}\" y1=\"{grid_top:.1}\" x2=\"{x:.1}\" y2=\"{grid_bot:.1}\" stroke=\"var(--border)\" stroke-width=\"1\"{dash} />"
        );
        let _ = write!(
            svg,
            "<text x=\"{x:.1}\" y=\"{:.1}\" text-anchor=\"middle\" fill=\"var(--muted)\" font-size=\"11.5\" font-family=\"ui-monospace,monospace\">{tick:.2}</text>",
            grid_bot + 16.0
        );
    }

    let mut row_y = pad_t;
    for row in &section.rows {
        write_polarization_row(
            &mut svg,
            row,
            RowLayout {
                top: row_y,
                pad_l,
                plot_w,
            },
        );
        row_y += ROW_H;
    }

    svg.push_str("</svg>");
    svg
}

fn write_polarization_row(svg: &mut String, row: &PolarizationRow, layout: RowLayout) {
    let RowLayout { top, pad_l, plot_w } = layout;
    let sx = |v: f64| (pad_l + TRACK_INSET_X) + v.clamp(0.0, 1.0) * (plot_w - 2.0 * TRACK_INSET_X);
    let track_y = top + 16.0;
    let track_h = 44.0;
    let cy = track_y + track_h / 2.0;
    let _ = write!(
        svg,
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"start\" fill=\"var(--muted)\" opacity=\"0.85\" font-size=\"11\" font-family=\"ui-monospace,monospace\">\u{2190} {}</text>",
        pad_l + 2.0,
        top + 11.5,
        row.left_label
    );
    let _ = write!(
        svg,
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"var(--muted)\" opacity=\"0.85\" font-size=\"11\" font-family=\"ui-monospace,monospace\">{} \u{2192}</text>",
        pad_l + plot_w - 2.0,
        top + 11.5,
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
    let row_name = escape_xml(&row.name);
    let row_sub = escape_xml(&row.sub);
    let _ = write!(
        svg,
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"var(--fg)\" font-size=\"13\" font-weight=\"600\" font-family=\"ui-monospace,monospace\">{row_name}</text>",
        pad_l - 10.0,
        cy - 2.0
    );
    let _ = write!(
        svg,
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"var(--muted)\" font-size=\"11.5\" font-family=\"ui-monospace,monospace\">{row_sub}</text>",
        pad_l - 10.0,
        cy + 13.0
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caseload::VerdictStatus;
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
            executed_stages: crate::report::model::ExecutedStages::default(),
            funnel: FunnelCounts::default(),
            canons: vec![
                // Intentionally unsorted by canon_path (descending score order)
                sample_canon(
                    "standard:z/rule-z",
                    "rule-z",
                    1.0,
                    vec![
                        ExhibitEntry {
                            exhibit_path: "src/b.rs".to_string(),
                            admissibility_score: 1.0,
                            admitted: true,
                            chunks: Vec::new(),
                            vet_scores: None,
                            vet_contested: None,
                        },
                        ExhibitEntry {
                            exhibit_path: "src/a.rs".to_string(),
                            admissibility_score: 0.0,
                            admitted: false,
                            chunks: Vec::new(),
                            vet_scores: None,
                            vet_contested: None,
                        },
                    ],
                ),
                sample_canon("standard:m/rule-m", "rule-m", 0.5, Vec::new()),
                sample_canon("standard:a/rule-a", "rule-a", 0.0, Vec::new()),
            ],
            classification: None,
            telemetry: None,
        }
    }

    fn combined_svgs(model: &ReportModel) -> String {
        render_score_sections(model)
            .into_iter()
            .map(|s| s.svg)
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn test_polarization_uses_deterministic_alphabetical_y() {
        let sections = render_score_sections(&sample_polarization_model());
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].stage, PolarizationStage::Docket);
        assert_eq!(sections[1].stage, PolarizationStage::Admit);

        let docket = extract_circles(&sections[0].svg);
        assert_eq!(docket.len(), 3);
        assert!(docket[0].3.starts_with("rule-a"));
        assert!(docket[1].3.starts_with("rule-m"));
        assert!(docket[2].3.starts_with("rule-z"));
        assert!(docket[0].1 < docket[1].1 && docket[1].1 < docket[2].1);

        let admit = extract_circles(&sections[1].svg);
        assert_eq!(admit.len(), 2);
        assert!(admit[0].3.contains("a.rs"));
        assert!(admit[1].3.contains("b.rs"));
        assert!(admit[0].1 < admit[1].1);
    }

    #[test]
    fn test_polarization_insets_track_bounds_for_extreme_scores() {
        let sections = render_score_sections(&sample_polarization_model());
        let svg = &sections[0].svg;
        let circles = extract_circles(svg);

        // Track bounds: pad_l = 108.0, plot_w = 720 - 108 - 18 = 594.0 => [108.0, 702.0]
        // Inset sx(0.0) = 118.0, sx(1.0) = 692.0
        assert!((circles[0].0 - 118.0).abs() < 0.1);
        assert!((circles[2].0 - 692.0).abs() < 0.1);
        for (cx, _, r, _, _) in &circles {
            assert!(cx - r > 108.0 && cx + r < 702.0);
        }
        assert!(svg.contains("x1=\"118.0\"") && svg.contains("x1=\"692.0\""));
    }

    #[test]
    fn test_polarization_uses_model_stage_thresholds() {
        let mut model = sample_polarization_model();
        model.thresholds = StageThresholds {
            classify: 0.55,
            docket: 0.25,
            admit: 0.75,
            vet: 0.70,
            vet_exception: 0.40,
            vet_construct_present: 0.20,
            vet_exception_satisfied: 0.90,
            audit: 0.60,
        };
        let sections = render_score_sections(&model);

        // sx(0.25) = 118.0 + 0.25 * 574.0 = 261.5; sx(0.75) = 118.0 + 0.75 * 574.0 = 548.5
        // Each section's first row threshold y1 = pad_t (6) + 16 - 2 = 20.0
        assert!(
            sections[0]
                .svg
                .contains("x1=\"261.5\" y1=\"20.0\" x2=\"261.5\""),
            "docket threshold line should reflect model.thresholds.docket (0.25)"
        );
        assert!(
            sections[1]
                .svg
                .contains("x1=\"548.5\" y1=\"20.0\" x2=\"548.5\""),
            "admit threshold line should reflect model.thresholds.admit (0.75)"
        );
    }

    fn dual_vet_sample_model() -> ReportModel {
        let mut pass_canon = sample_canon("standard:a/pass-rule", "pass-rule", 0.9, Vec::new());
        pass_canon.vet_score = Some(0.95);
        pass_canon.vet_exception_score = Some(0.05);
        pass_canon.vetted = Some(true);

        let mut exc_canon = sample_canon("standard:b/exc-rule", "exc-rule", 0.9, Vec::new());
        exc_canon.vet_score = Some(0.914);
        exc_canon.vet_exception_score = Some(0.880);
        exc_canon.vetted = Some(false);
        exc_canon.audit_score = Some(0.92);
        exc_canon.audit_status = Some(VerdictStatus::Pass);

        let mut contested_canon =
            sample_canon("standard:c/fail-rule", "fail-rule", 0.9, Vec::new());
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
            executed_stages: crate::report::model::ExecutedStages::default(),
            funnel: FunnelCounts::default(),
            canons: vec![pass_canon, exc_canon, contested_canon],
            classification: None,
            telemetry: None,
        }
    }

    #[test]
    fn test_polarization_renders_dual_vet_rows_and_polarity_labels() {
        let sections = render_score_sections(&dual_vet_sample_model());
        assert_eq!(
            sections.iter().map(|s| s.stage).collect::<Vec<_>>(),
            vec![
                PolarizationStage::Docket,
                PolarizationStage::Vet,
                PolarizationStage::Audit
            ]
        );
        let svg = combined_svgs(&dual_vet_sample_model());
        assert!(svg.contains(">exception</text>"));
        assert!(svg.contains(">compliant</text>"));
        assert!(svg.contains(">verdict</text>"));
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
        let svg = combined_svgs(&dual_vet_sample_model());
        let circles = extract_circles(&svg);
        assert_eq!(circles.len(), 11);

        let vet_exc = &circles[3..6];
        let vet_direct = &circles[6..9];
        assert_eq!(
            [&vet_direct[0].4, &vet_direct[1].4, &vet_direct[2].4],
            [
                &"var(--success)".to_string(),
                &"var(--warning)".to_string(),
                &"var(--chart-1)".to_string()
            ]
        );
        // exception row uses muted gray below threshold (< 0.50) and amber at/above threshold (>= 0.50).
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
        let mut canon = sample_canon("standard:a/direct-only", "direct-only", 0.9, Vec::new());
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
            executed_stages: crate::report::model::ExecutedStages::default(),
            funnel: FunnelCounts::default(),
            canons: vec![canon],
            classification: None,
            telemetry: None,
        };

        let sections = render_score_sections(&model);
        let vet = sections
            .iter()
            .find(|s| s.stage == PolarizationStage::Vet)
            .expect("vet section");
        assert!(vet.svg.contains(">compliant</text>"));
        assert!(!vet.svg.contains(">exception</text>"));
        assert!(!vet.svg.contains(">present</text>"));
        assert!(!vet.svg.contains(">exc sat</text>"));
    }

    fn multi_gate_vet_sample_model() -> ReportModel {
        let mut absent_canon =
            sample_canon("standard:a/absent-rule", "absent-rule", 0.9, Vec::new());
        absent_canon.vet_score = Some(0.103);
        absent_canon.vet_exception_score = Some(0.040);
        absent_canon.vet_construct_present_score = Some(0.080);
        absent_canon.vet_exception_satisfied_score = None;
        absent_canon.vetted = Some(true);

        let mut exc_sat_canon =
            sample_canon("standard:b/exc-sat-rule", "exc-sat-rule", 0.9, Vec::new());
        exc_sat_canon.vet_score = Some(0.250);
        exc_sat_canon.vet_exception_score = Some(0.850);
        exc_sat_canon.vet_construct_present_score = Some(0.920);
        exc_sat_canon.vet_exception_satisfied_score = Some(0.960);
        exc_sat_canon.vetted = Some(true);

        let mut contested_canon = sample_canon(
            "standard:c/contested-rule",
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
            executed_stages: crate::report::model::ExecutedStages::default(),
            funnel: FunnelCounts::default(),
            canons: vec![absent_canon, exc_sat_canon, contested_canon],
            classification: None,
            telemetry: None,
        }
    }

    #[test]
    fn test_polarization_renders_construct_present_and_exc_sat_row_labels() {
        let sections = render_score_sections(&multi_gate_vet_sample_model());
        assert_eq!(
            sections.iter().map(|s| s.stage).collect::<Vec<_>>(),
            vec![
                PolarizationStage::Docket,
                PolarizationStage::Vet,
                PolarizationStage::Audit
            ]
        );
        let vet = &sections[1];
        let ordered_labels = [
            ">present</text>",
            ">exception</text>",
            ">exc sat</text>",
            ">compliant</text>",
        ];
        let mut last_pos = 0;
        for expected in ordered_labels {
            let pos = vet.svg[last_pos..]
                .find(expected)
                .map(|p| last_pos + p)
                .unwrap_or_else(|| panic!("missing or out-of-order label: {expected}"));
            last_pos = pos + expected.len();
        }
        for polarity in [
            "\u{2190} absent",
            "present \u{2192}",
            "\u{2190} unsatisfied",
            "satisfied \u{2192}",
        ] {
            assert!(
                vet.svg.contains(polarity),
                "missing polarity label: {polarity}"
            );
        }
    }

    #[test]
    fn test_polarization_colors_and_tooltips_for_construct_present_and_exc_sat() {
        let svg = combined_svgs(&multi_gate_vet_sample_model());
        // 3 docket + 3 present + 3 exception + 2 exc sat + 3 compliant + 1 audit = 15
        let circles = extract_circles(&svg);
        assert_eq!(circles.len(), 15);

        let vet_present = &circles[3..6];
        let vet_exc_sat = &circles[9..11];
        let vet_direct = &circles[11..14];

        assert_eq!(
            [&vet_direct[0].4, &vet_direct[1].4, &vet_direct[2].4],
            [
                &"var(--muted)".to_string(),
                &"var(--muted)".to_string(),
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

    mod classify_scores {
        use super::*;

        fn classify_sample_model() -> ReportModel {
            let mut model = sample_polarization_model();
            let mut scores = BTreeMap::new();
            scores.insert(
                "docs/tutorial.md".to_string(),
                BTreeMap::from([
                    ("diataxis:tutorial".to_string(), 0.88),
                    ("audience:ai".to_string(), 0.65),
                ]),
            );
            scores.insert(
                "docs/adr-001.md".to_string(),
                BTreeMap::from([
                    ("diataxis:tutorial".to_string(), 0.22),
                    ("doc:adr".to_string(), 0.91),
                ]),
            );
            model.classification = Some(crate::caseload::CaseloadClassification::standalone(
                0.65, scores,
            ));
            model
        }

        #[test]
        fn test_classify_scores_strip_plot_multi_class_ordering_and_pad_l() {
            let sections = render_score_sections(&classify_sample_model());
            assert_eq!(sections[0].stage, PolarizationStage::Classify);
            assert_eq!(sections[0].title, "Classify Scores");
            assert_eq!(sections[1].stage, PolarizationStage::Docket);

            let classify = &sections[0];
            assert!(classify.description.contains("0.65"));
            assert!(classify.anomalies.is_empty());

            // Rows appear in deterministic alphabetical order by semantic-class slug.
            let ordered_labels = [
                ">audience:ai</text>",
                ">diataxis:tutorial</text>",
                ">doc:adr</text>",
            ];
            let mut last_pos = 0;
            for expected in ordered_labels {
                let pos = classify.svg[last_pos..]
                    .find(expected)
                    .map(|p| last_pos + p)
                    .unwrap_or_else(|| panic!("missing or out-of-order class row: {expected}"));
                last_pos = pos + expected.len();
            }
            for needle in [
                ">n=1</text>",
                ">n=2</text>",
                "\u{2190} not matched",
                "matched \u{2192}",
                // Long slug `diataxis:tutorial` (17 chars) expands pad_l beyond default 108.0 -> 156.0.
                "<rect x=\"156.0\" y=\"",
            ] {
                assert!(classify.svg.contains(needle), "missing {needle}");
            }
        }

        #[test]
        fn test_classify_scores_strip_plot_threshold_and_dot_polarity() {
            let sections = render_score_sections(&classify_sample_model());
            let classify = &sections[0];
            // Threshold line at 0.65: (156 + 10) + 0.65 * (546 - 20) = 507.9.
            assert!(classify.svg.contains("x1=\"507.9\" y1=\""));

            // 1 (audience:ai) + 2 (diataxis:tutorial) + 1 (doc:adr) = 4 dots.
            let circles = extract_circles(&classify.svg);
            let summary: Vec<(&str, &str)> = circles
                .iter()
                .map(|c| (c.3.as_str(), c.4.as_str()))
                .collect();
            assert_eq!(
                summary,
                vec![
                    ("docs/tutorial.md — audience:ai 0.650", "var(--chart-1)"),
                    ("docs/adr-001.md — diataxis:tutorial 0.220", "var(--muted)"),
                    (
                        "docs/tutorial.md — diataxis:tutorial 0.880",
                        "var(--chart-1)"
                    ),
                    ("docs/adr-001.md — doc:adr 0.910", "var(--chart-1)"),
                ]
            );
        }

        #[test]
        fn test_classify_scores_omitted_when_absent_or_empty() {
            // Absent classification
            let mut model = sample_polarization_model();
            model.classification = None;
            let sections = render_score_sections(&model);
            assert!(
                sections
                    .iter()
                    .all(|s| s.stage != PolarizationStage::Classify)
            );

            // Empty outer scores map
            model.classification = Some(crate::caseload::CaseloadClassification::standalone(
                0.50,
                BTreeMap::new(),
            ));
            let sections = render_score_sections(&model);
            assert!(
                sections
                    .iter()
                    .all(|s| s.stage != PolarizationStage::Classify)
            );

            // Non-empty outer map with empty inner maps
            model.classification = Some(crate::caseload::CaseloadClassification::standalone(
                0.50,
                BTreeMap::from([("src/a.rs".to_string(), BTreeMap::new())]),
            ));
            let sections = render_score_sections(&model);
            assert!(
                sections
                    .iter()
                    .all(|s| s.stage != PolarizationStage::Classify)
            );
        }

        #[test]
        fn test_classify_scores_xml_escaping_and_html_anomalies_rider() {
            let mut model = sample_polarization_model();
            let mut classification = crate::caseload::CaseloadClassification::standalone(
                0.50,
                BTreeMap::from([(
                    "docs/a&b<1>.md".to_string(),
                    BTreeMap::from([("custom:<tag>&\"x\"".to_string(), 0.72)]),
                )]),
            );
            classification
                .anomalies
                .push("truncated <exhibit> & skipped".to_string());
            model.classification = Some(classification);

            let html = crate::report::html::render_html(&model);
            assert!(html.contains("<h2>2. Classify Scores</h2>"));
            assert!(html.contains("<h2>3. Docket Scores</h2>"));
            assert!(html.contains("Not matched"));
            assert!(html.contains("Matched"));
            // Escaped row slug and tooltip
            assert!(html.contains(">custom:&lt;tag&gt;&amp;&quot;x&quot;</text>"));
            assert!(html.contains(
                "data-tip=\"docs/a&amp;b&lt;1&gt;.md — custom:&lt;tag&gt;&amp;&quot;x&quot; 0.720\""
            ));
            // Escaped diagnostic anomaly rider
            assert!(html.contains(
                "<ul class=\"score-rider\"><li><code>anomaly</code> &mdash; truncated &lt;exhibit&gt; &amp; skipped</li></ul>"
            ));
            assert!(!html.contains("<tag>"));
            assert!(!html.contains("<exhibit>"));
        }
    }
}
