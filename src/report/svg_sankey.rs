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

//! Pure Rust inline SVG Sankey emitter for the Caseload Sieve funnel.

use super::model::ReportModel;
use super::svg_charts::{escape_xml, format_ms};
use crate::telemetry::PipelineStage;
use std::fmt::Write as _;

const C_ACTIVE: &str = "var(--chart-1)";
const C_MUTED: &str = "var(--muted)";
const C_PASS: &str = "var(--success)";
const C_FAIL: &str = "var(--error)";

struct SankeyNode {
    col: usize,
    y: f64,
    h: f64,
    val: usize,
    label: String,
    sub: String,
    color: &'static str,
}

struct SankeyLink {
    src: usize,
    dst: usize,
    val: usize,
    color: &'static str,
    tip: String,
}

const TOP_RAIL_Y: f64 = 42.0;
const MIN_NODE_GAP: f64 = 20.0;
const BASE_VIEWBOX_H: f64 = 292.0;
const BOTTOM_PADDING: f64 = 24.0;
const MAX_BAR_H: f64 = 150.0;
const MIN_BAR_H: f64 = 10.0;
const LEGACY_VIEWBOX_W: f64 = 740.0;
const CORPUS_VIEWBOX_W: f64 = 860.0;
const LEGACY_COL_X: [f64; 5] = [16.0, 188.0, 360.0, 532.0, 706.0];
const CORPUS_COL_X: [f64; 6] = [16.0, 178.0, 340.0, 502.0, 664.0, 826.0];

/// Emits a responsive inline `<svg>` Sankey funnel for the Caseload Sieve.
pub(crate) fn render_sankey_svg(model: &ReportModel) -> String {
    let f = &model.funnel;
    let corpus = f.corpus_count.filter(|&c| c > 0);
    if f.candidates == 0 && corpus.is_none() {
        return "<p class=\"sub\">No candidate canons matched in this Caseload.</p>".to_string();
    }
    let has_corpus = corpus.is_some();
    let max_val = corpus.unwrap_or(f.candidates).max(f.candidates).max(1) as f64;
    let bh = |v: usize| -> f64 {
        if v == 0 {
            0.0
        } else {
            (MAX_BAR_H * (v as f64 / max_val).sqrt()).max(MIN_BAR_H)
        }
    };
    let mut nodes = build_sankey_nodes(model, has_corpus);
    let links = build_sankey_links(model, has_corpus);
    let (col_x, view_w): (&[f64], f64) = if has_corpus {
        (&CORPUS_COL_X, CORPUS_VIEWBOX_W)
    } else {
        (&LEGACY_COL_X, LEGACY_VIEWBOX_W)
    };
    let view_h = layout_sankey_columns(&mut nodes, col_x.len(), has_corpus, bh);
    let node_w = 14.0_f64;

    let mut svg = format!(
        "<svg viewBox=\"0 0 {view_w:.0} {view_h:.0}\" role=\"img\" aria-label=\"Caseload Sieve Sankey\">"
    );
    write_sankey_headers(&mut svg, col_x, node_w, model, has_corpus);
    write_sankey_links(&mut svg, &nodes, &links, col_x, node_w, bh);
    write_sankey_nodes(&mut svg, &nodes, col_x, node_w);
    svg.push_str("</svg>");
    svg
}

/// Positions visible nodes in each column top-to-bottom without vertical overlap and returns
/// the required SVG viewBox height.
fn layout_sankey_columns<F>(
    nodes: &mut [SankeyNode],
    num_cols: usize,
    has_corpus: bool,
    bh: F,
) -> f64
where
    F: Fn(usize) -> f64,
{
    let mut next_y = vec![TOP_RAIL_Y; num_cols];
    let mut max_bottom = 0.0_f64;
    for node in nodes.iter_mut() {
        if node.val == 0 {
            continue;
        }
        let col = node.col;
        let y = next_y[col];
        let h = bh(node.val);
        node.y = y;
        node.h = h;
        next_y[col] = y + h + MIN_NODE_GAP;
        max_bottom = max_bottom.max(y + h + BOTTOM_PADDING);
    }
    if has_corpus {
        let discover_bar_sum: f64 = nodes
            .iter()
            .filter(|n| n.col == 1 && n.val > 0)
            .map(|n| n.h)
            .sum();
        if discover_bar_sum > 0.0
            && let Some(corpus_node) = nodes.first_mut()
            && corpus_node.val > 0
        {
            corpus_node.h = discover_bar_sum;
            max_bottom = max_bottom.max(TOP_RAIL_Y + discover_bar_sum + BOTTOM_PADDING);
        }
    }
    max_bottom.ceil().max(BASE_VIEWBOX_H)
}

fn push_leading_nodes(nodes: &mut Vec<SankeyNode>, model: &ReportModel, has_corpus: bool) {
    let f = &model.funnel;
    if let Some(corpus) = f.corpus_count.filter(|&n| has_corpus && n > 0) {
        let ut = f
            .untriggered
            .unwrap_or_else(|| corpus.saturating_sub(f.candidates));
        nodes.push(sankey_node(
            0,
            corpus,
            corpus.to_string(),
            "canons",
            C_ACTIVE,
        ));
        nodes.push(sankey_node(
            1,
            f.candidates,
            f.candidates.to_string(),
            "candidates",
            C_ACTIVE,
        ));
        nodes.push(sankey_node(1, ut, ut.to_string(), "un-triggered", C_MUTED));
    } else {
        nodes.push(sankey_node(
            0,
            f.candidates,
            f.candidates.to_string(),
            "candidates",
            C_ACTIVE,
        ));
    }
}

fn build_sankey_nodes(model: &ReportModel, has_corpus: bool) -> Vec<SankeyNode> {
    let f = &model.funnel;
    let c = usize::from(has_corpus);
    let mut nodes = Vec::with_capacity(if has_corpus { 11 } else { 9 });
    push_leading_nodes(&mut nodes, model, has_corpus);
    let adm_sub = format!("{} exhibits", f.admitted_exhibits);
    let specs = [
        (
            1 + c,
            f.docketed,
            f.docketed.to_string(),
            "docketed",
            C_ACTIVE,
        ),
        (
            1 + c,
            f.dismissed,
            f.dismissed.to_string(),
            "dismissed",
            C_MUTED,
        ),
        (
            2 + c,
            f.admitted_cases,
            f.admitted_cases.to_string(),
            adm_sub.as_str(),
            C_ACTIVE,
        ),
        (
            2 + c,
            f.excluded_cases,
            f.excluded_cases.to_string(),
            "0 exhibits",
            C_MUTED,
        ),
        (
            3 + c,
            f.contested,
            f.contested.to_string(),
            "contested",
            C_ACTIVE,
        ),
        (
            3 + c,
            f.vetted,
            f.vetted.to_string(),
            "vetted (pass)",
            C_PASS,
        ),
        (
            4 + c,
            f.audit_failed,
            format!("{} FAIL", f.audit_failed),
            "violation",
            C_FAIL,
        ),
        (
            4 + c,
            f.audit_passed,
            format!("{} PASS", f.audit_passed),
            "audited",
            C_PASS,
        ),
    ];
    for (col, val, label, sub, color) in specs {
        nodes.push(sankey_node(col, val, label, sub, color));
    }
    nodes
}

fn push_corpus_links(
    specs: &mut Vec<(usize, usize, usize, &'static str, String)>,
    f: &super::model::FunnelCounts,
) {
    let Some(corpus) = f.corpus_count.filter(|&n| n > 0) else {
        return;
    };
    let ut = f
        .untriggered
        .unwrap_or_else(|| corpus.saturating_sub(f.candidates));
    specs.push((
        0,
        1,
        f.candidates,
        C_ACTIVE,
        format!(
            "{} candidate canon(s) matched in discover (out of {corpus})",
            f.candidates
        ),
    ));
    specs.push((
        0,
        2,
        ut,
        C_MUTED,
        format!("{ut} canon(s) pruned deterministically in discover (0 tokens)"),
    ));
}

fn build_sankey_links(model: &ReportModel, has_corpus: bool) -> Vec<SankeyLink> {
    let f = &model.funnel;
    let mut specs = Vec::with_capacity(if has_corpus { 10 } else { 8 });
    if has_corpus {
        push_corpus_links(&mut specs, f);
    }
    let (cand, b) = if has_corpus { (1, 2) } else { (0, 0) };
    specs.extend([
        (
            cand,
            b + 1,
            f.docketed,
            C_ACTIVE,
            format!("{} case(s) opened in docket (>= 0.50)", f.docketed),
        ),
        (
            cand,
            b + 2,
            f.dismissed,
            C_MUTED,
            format!("{} candidate(s) dismissed in docket (< 0.50)", f.dismissed),
        ),
        (
            b + 1,
            b + 3,
            f.admitted_cases,
            C_ACTIVE,
            format!(
                "{} active case(s) with {} admitted exhibit(s)",
                f.admitted_cases, f.admitted_exhibits
            ),
        ),
        (
            b + 1,
            b + 4,
            f.excluded_cases,
            C_MUTED,
            format!(
                "{} docketed case(s) excluded with 0 admitted exhibits",
                f.excluded_cases
            ),
        ),
        (
            b + 3,
            b + 5,
            f.contested,
            C_ACTIVE,
            format!("{} case(s) contested in vet (< 0.80) -> audit", f.contested),
        ),
        (
            b + 3,
            b + 6,
            f.vetted,
            C_PASS,
            format!(
                "{} case(s) cleared on the papers in vet (>= 0.80)",
                f.vetted
            ),
        ),
        (
            b + 5,
            b + 7,
            f.audit_failed,
            C_FAIL,
            format!("{} contested trial(s) failed compliance", f.audit_failed),
        ),
        (
            b + 5,
            b + 8,
            f.audit_passed,
            C_PASS,
            format!("{} contested trial(s) passed compliance", f.audit_passed),
        ),
    ]);
    specs
        .into_iter()
        .filter(|(_, _, val, _, _)| *val > 0)
        .map(|(src, dst, val, color, tip)| SankeyLink {
            src,
            dst,
            val,
            color,
            tip,
        })
        .collect()
}

fn sankey_node(
    col: usize,
    val: usize,
    label: String,
    sub: &str,
    color: &'static str,
) -> SankeyNode {
    SankeyNode {
        col,
        y: 0.0,
        h: 0.0,
        val,
        label,
        sub: sub.to_string(),
        color,
    }
}

fn write_sankey_headers(
    svg: &mut String,
    col_x: &[f64],
    node_w: f64,
    model: &ReportModel,
    has_corpus: bool,
) {
    let stage_time = |st: PipelineStage| -> String {
        model
            .telemetry
            .as_ref()
            .and_then(|t| t.stages.iter().find(|s| s.stage == st))
            .map(|s| format_ms(s.duration_ms))
            .unwrap_or_default()
    };
    let mut headers = Vec::with_capacity(col_x.len());
    if has_corpus {
        headers.push(("corpus", "0 tok".to_string()));
    }
    headers.extend([
        ("discover", stage_time(PipelineStage::Discover)),
        ("docket", stage_time(PipelineStage::Docket)),
        ("admit", stage_time(PipelineStage::Admit)),
        ("vet", stage_time(PipelineStage::Vet)),
        ("audit", stage_time(PipelineStage::Audit)),
    ]);
    let last_idx = headers.len().saturating_sub(1);
    for (idx, (name, sub)) in headers.iter().enumerate() {
        let is_last = idx == last_idx;
        let tx = if is_last {
            col_x[idx] + node_w
        } else {
            col_x[idx]
        };
        let anchor = if is_last { "end" } else { "start" };
        let _ = write!(
            svg,
            "<text x=\"{tx:.1}\" y=\"14\" text-anchor=\"{anchor}\" fill=\"var(--fg)\" font-size=\"11.5\" font-weight=\"600\" font-family=\"ui-monospace,monospace\">{name}</text>"
        );
        if !sub.is_empty() {
            let _ = write!(
                svg,
                "<text x=\"{tx:.1}\" y=\"27\" text-anchor=\"{anchor}\" fill=\"var(--muted)\" font-size=\"10\" font-family=\"ui-monospace,monospace\">{sub}</text>"
            );
        }
    }
}

fn write_sankey_links<F>(
    svg: &mut String,
    nodes: &[SankeyNode],
    links: &[SankeyLink],
    col_x: &[f64],
    node_w: f64,
    bh: F,
) where
    F: Fn(usize) -> f64,
{
    let mut s_off = vec![0.0_f64; nodes.len()];
    let mut t_off = vec![0.0_f64; nodes.len()];
    for link in links {
        let sn = &nodes[link.src];
        let tn = &nodes[link.dst];
        let link_w = bh(link.val);
        let sum_s: f64 = links
            .iter()
            .filter(|l| l.src == link.src)
            .map(|l| bh(l.val))
            .sum();
        let sum_t: f64 = links
            .iter()
            .filter(|l| l.dst == link.dst)
            .map(|l| bh(l.val))
            .sum();
        if sum_s <= 0.0 || sum_t <= 0.0 {
            continue;
        }
        let h1 = (link_w / sum_s) * sn.h;
        let h2 = (link_w / sum_t) * tn.h;
        let x1 = col_x[sn.col] + node_w;
        let y1 = sn.y + s_off[link.src];
        let x2 = col_x[tn.col];
        let y2 = tn.y + t_off[link.dst];
        s_off[link.src] += h1;
        t_off[link.dst] += h2;
        let cx = (x1 + x2) / 2.0;
        let op = if link.color == C_MUTED {
            "0.22"
        } else {
            "0.42"
        };
        let tip = escape_xml(&link.tip);
        let _ = write!(
            svg,
            "<path d=\"M {x1:.1} {y1:.1} C {cx:.1} {y1:.1}, {cx:.1} {y2:.1}, {x2:.1} {y2:.1} L {x2:.1} {:.1} C {cx:.1} {:.1}, {cx:.1} {:.1}, {x1:.1} {:.1} Z\" fill=\"{}\" opacity=\"{op}\" class=\"sankey-link\" data-tip=\"{tip}\" />",
            y2 + h2,
            y2 + h2,
            y1 + h1,
            y1 + h1,
            link.color
        );
    }
}

fn write_sankey_nodes(svg: &mut String, nodes: &[SankeyNode], col_x: &[f64], node_w: f64) {
    let last_col = col_x.len().saturating_sub(1);
    for node in nodes {
        if node.val == 0 {
            continue;
        }
        let x = col_x[node.col];
        let h = node.h;
        let op = if node.color == C_MUTED {
            "0.55"
        } else {
            "0.95"
        };
        let _ = write!(
            svg,
            "<rect x=\"{x:.1}\" y=\"{:.1}\" width=\"{node_w:.1}\" height=\"{h:.1}\" rx=\"3\" fill=\"{}\" opacity=\"{op}\" />",
            node.y, node.color
        );
        let is_last = node.col == last_col;
        let lx = if is_last { x - 7.0 } else { x + node_w + 7.0 };
        let anchor = if is_last { "end" } else { "start" };
        let ly = node.y + h / 2.0;
        let lbl = escape_xml(&node.label);
        let sub = escape_xml(&node.sub);
        let _ = write!(
            svg,
            "<text x=\"{lx:.1}\" y=\"{:.1}\" text-anchor=\"{anchor}\" fill=\"var(--fg)\" font-size=\"11.5\" font-weight=\"600\" font-family=\"ui-monospace,monospace\">{lbl}</text>",
            ly - 1.0
        );
        let _ = write!(
            svg,
            "<text x=\"{lx:.1}\" y=\"{:.1}\" text-anchor=\"{anchor}\" fill=\"var(--muted)\" font-size=\"10\" font-family=\"ui-monospace,monospace\">{sub}</text>",
            ly + 11.0
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::model::{FunnelCounts, ReportModel, StageThresholds};
    use std::collections::BTreeMap;

    fn model_with_funnel(funnel: FunnelCounts) -> ReportModel {
        ReportModel {
            pr_title: None,
            verdict_status: None,
            verdict_summary: None,
            exhibit_columns: Vec::new(),
            diff_patches: BTreeMap::new(),
            modified_files: 1,
            thresholds: StageThresholds::default(),
            funnel,
            canons: Vec::new(),
            telemetry: None,
        }
    }

    fn extract_svg_rects(svg: &str) -> Vec<(f64, f64, f64)> {
        let mut rects = Vec::new();
        let mut rest = svg;
        while let Some(idx) = rest.find("<rect ") {
            rest = &rest[idx + 6..];
            let end = rest.find("/>").expect("closing rect");
            let tag = &rest[..end];
            let attr = |name: &str| -> f64 {
                let needle = format!("{name}=\"");
                let start = tag.find(&needle).expect("rect attr") + needle.len();
                let val_end = tag[start..].find('"').expect("closing quote") + start;
                tag[start..val_end].parse::<f64>().expect("numeric attr")
            };
            rects.push((attr("x"), attr("y"), attr("height")));
            rest = &rest[end + 2..];
        }
        rects
    }

    fn extract_viewbox(svg: &str) -> (f64, f64) {
        let needle = "viewBox=\"0 0 ";
        let start = svg.find(needle).expect("viewBox") + needle.len();
        let end = svg[start..].find('"').expect("viewBox end") + start;
        let mut parts = svg[start..end].split_whitespace();
        let w = parts
            .next()
            .expect("viewBox width")
            .parse::<f64>()
            .expect("numeric width");
        let h = parts
            .next()
            .expect("viewBox height")
            .parse::<f64>()
            .expect("numeric height");
        (w, h)
    }

    fn assert_no_vertical_overlap(svg: &str) {
        let (_, view_h) = extract_viewbox(svg);
        let mut by_col: BTreeMap<i32, Vec<(f64, f64)>> = BTreeMap::new();
        for (x, y, h) in extract_svg_rects(svg) {
            assert!(
                y + h <= view_h,
                "rect bottom {} exceeds viewBox height {}",
                y + h,
                view_h
            );
            by_col.entry(x.round() as i32).or_default().push((y, h));
        }
        for (col_x, mut rects) in by_col {
            rects.sort_by(|a, b| a.0.total_cmp(&b.0));
            for pair in rects.windows(2) {
                let prev_bottom = pair[0].0 + pair[0].1;
                assert!(
                    prev_bottom + MIN_NODE_GAP <= pair[1].0 + 0.2,
                    "overlap in col x={col_x}: prev_bottom={prev_bottom}, next_y={}",
                    pair[1].0
                );
            }
        }
    }

    #[test]
    fn test_sankey_pass_audited_aligns_to_top_rail_and_omits_on_papers_in_col4() {
        let model = model_with_funnel(FunnelCounts {
            candidates: 20,
            docketed: 12,
            dismissed: 8,
            admitted_cases: 10,
            excluded_cases: 2,
            admitted_exhibits: 14,
            excluded_exhibits: 3,
            vetted: 7,
            contested: 3,
            audit_passed: 3,
            audit_failed: 0,
            ..FunnelCounts::default()
        });
        let svg = render_sankey_svg(&model);
        let (view_w, _) = extract_viewbox(&svg);
        assert!((view_w - LEGACY_VIEWBOX_W).abs() < 0.5);
        assert!(!svg.contains("un-triggered"));
        let col4_rects: Vec<_> = extract_svg_rects(&svg)
            .into_iter()
            .filter(|(x, _, _)| (*x - 706.0).abs() < 0.5)
            .collect();
        assert_eq!(
            col4_rects.len(),
            1,
            "only PASS audited should appear in col 4"
        );
        assert!(
            (col4_rects[0].1 - TOP_RAIL_Y).abs() < 0.1,
            "PASS audited should align to top rail y={TOP_RAIL_Y}, got {}",
            col4_rects[0].1
        );
        assert!(
            !svg.contains("on papers"),
            "redundant PASS on papers node should not appear in column 4"
        );
        assert!(svg.contains("vetted (pass)"));
    }

    #[test]
    fn test_sankey_stacks_fail_above_pass_when_failures_present() {
        let model = model_with_funnel(FunnelCounts {
            candidates: 12,
            docketed: 8,
            dismissed: 4,
            admitted_cases: 6,
            excluded_cases: 2,
            admitted_exhibits: 8,
            excluded_exhibits: 1,
            vetted: 2,
            contested: 4,
            audit_passed: 2,
            audit_failed: 2,
            ..FunnelCounts::default()
        });
        let svg = render_sankey_svg(&model);
        let col4_rects: Vec<_> = extract_svg_rects(&svg)
            .into_iter()
            .filter(|(x, _, _)| (*x - 706.0).abs() < 0.5)
            .collect();
        assert_eq!(col4_rects.len(), 2);
        assert!((col4_rects[0].1 - TOP_RAIL_Y).abs() < 0.1);
        assert!(
            col4_rects[1].1 >= col4_rects[0].1 + col4_rects[0].2 + MIN_NODE_GAP - 0.2,
            "PASS audited must stack cleanly below FAIL without overlap"
        );
    }

    #[test]
    fn test_sankey_zero_vertical_overlap_across_skewed_ratios() {
        let cases = [
            // PR #518 ratio: docketed > dismissed (>55% of candidates)
            FunnelCounts {
                candidates: 37,
                docketed: 21,
                dismissed: 16,
                admitted_cases: 18,
                excluded_cases: 3,
                admitted_exhibits: 24,
                excluded_exhibits: 4,
                vetted: 12,
                contested: 6,
                audit_passed: 5,
                audit_failed: 1,
                ..FunnelCounts::default()
            },
            // Extreme 99:1 skew (legacy 5-column)
            FunnelCounts {
                candidates: 100,
                docketed: 99,
                dismissed: 1,
                admitted_cases: 98,
                excluded_cases: 1,
                admitted_exhibits: 120,
                excluded_exhibits: 2,
                vetted: 1,
                contested: 97,
                audit_passed: 1,
                audit_failed: 96,
                ..FunnelCounts::default()
            },
            // PR #531 ratio: 172 corpus -> 40 candidates (132 un-triggered) -> 1 trial
            FunnelCounts {
                corpus_count: Some(172),
                untriggered: Some(132),
                candidates: 40,
                docketed: 12,
                dismissed: 28,
                admitted_cases: 8,
                excluded_cases: 4,
                admitted_exhibits: 12,
                excluded_exhibits: 6,
                vetted: 7,
                contested: 1,
                audit_passed: 1,
                audit_failed: 0,
            },
            // Extreme skewed corpus ratio: 172 -> 2 -> 1
            FunnelCounts {
                corpus_count: Some(172),
                untriggered: Some(170),
                candidates: 2,
                docketed: 2,
                dismissed: 0,
                admitted_cases: 1,
                excluded_cases: 1,
                admitted_exhibits: 2,
                excluded_exhibits: 1,
                vetted: 0,
                contested: 1,
                audit_passed: 0,
                audit_failed: 1,
            },
            // Zero-candidate corpus pruning: 172 -> 0 candidates (172 un-triggered)
            FunnelCounts {
                corpus_count: Some(172),
                untriggered: Some(172),
                candidates: 0,
                ..FunnelCounts::default()
            },
        ];

        for funnel in cases {
            let svg = render_sankey_svg(&model_with_funnel(funnel));
            assert_no_vertical_overlap(&svg);
        }
    }

    #[test]
    fn test_sankey_corpus_column_preserves_downstream_legibility_on_172_to_2_to_1() {
        let model = model_with_funnel(FunnelCounts {
            corpus_count: Some(172),
            untriggered: Some(170),
            candidates: 2,
            docketed: 2,
            dismissed: 0,
            admitted_cases: 1,
            excluded_cases: 1,
            admitted_exhibits: 1,
            excluded_exhibits: 1,
            vetted: 0,
            contested: 1,
            audit_passed: 0,
            audit_failed: 1,
        });
        let svg = render_sankey_svg(&model);
        let (view_w, _) = extract_viewbox(&svg);
        assert!((view_w - CORPUS_VIEWBOX_W).abs() < 0.5);
        assert!(svg.contains(">corpus<"));
        assert!(svg.contains(">un-triggered<"));
        assert_no_vertical_overlap(&svg);

        // Corpus bar height equals the sum of the discover bar heights (constant-thickness ribbons)
        let rects = extract_svg_rects(&svg);
        let col0_corpus = rects
            .iter()
            .find(|(x, _, _)| (*x - CORPUS_COL_X[0]).abs() < 0.5)
            .expect("col 0 corpus rect");
        let col1_height_sum: f64 = rects
            .iter()
            .filter(|(x, _, _)| (*x - CORPUS_COL_X[1]).abs() < 0.5)
            .map(|(_, _, h)| *h)
            .sum();
        assert!(
            (col0_corpus.2 - col1_height_sum).abs() < 0.2,
            "corpus height ({}) should match sum of discover bar heights ({col1_height_sum})",
            col0_corpus.2
        );

        // Non-linear scaling keeps downstream bars above the minimum floor and distinct (h(2) > h(1))
        let col1_cand = rects
            .iter()
            .find(|(x, y, _)| (*x - CORPUS_COL_X[1]).abs() < 0.5 && (*y - TOP_RAIL_Y).abs() < 0.1)
            .expect("col 1 candidates rect");
        let col5_fail = rects
            .iter()
            .find(|(x, _, _)| (*x - CORPUS_COL_X[5]).abs() < 0.5)
            .expect("col 5 fail rect");
        assert!(
            col5_fail.2 > MIN_BAR_H,
            "single-trial bar should exceed floor {MIN_BAR_H}, got {}",
            col5_fail.2
        );
        assert!(
            col1_cand.2 > col5_fail.2 + 2.0,
            "2-candidate bar ({}) should remain visibly taller than 1-trial bar ({})",
            col1_cand.2,
            col5_fail.2
        );
    }
}
