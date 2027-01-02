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
use super::svg_sankey_data::{C_MUTED, SankeyColumns, SankeyLink, SankeyNode, build_sankey_graph};
use crate::telemetry::PipelineStage;
use std::fmt::Write as _;

const TOP_RAIL_Y: f64 = 42.0;
const MIN_NODE_GAP: f64 = 20.0;
const BASE_VIEWBOX_H: f64 = 292.0;
const BOTTOM_PADDING: f64 = 24.0;
const MAX_BAR_H: f64 = 150.0;
const MIN_BAR_H: f64 = 10.0;
const LEGACY_VIEWBOX_W: f64 = 794.0;
const CORPUS_VIEWBOX_W: f64 = 926.0;
const SEVEN_COL_VIEWBOX_W: f64 = 1028.0;
const LEGACY_COL_X: [f64; 5] = [16.0, 188.0, 360.0, 532.0, 760.0];
const CORPUS_COL_X: [f64; 6] = [16.0, 178.0, 340.0, 502.0, 664.0, 892.0];
const SEVEN_COL_X: [f64; 7] = [16.0, 166.0, 316.0, 466.0, 616.0, 766.0, 994.0];

/// Rendered Sankey SVG plus flags indicating which empty-stage labels appeared.
pub(crate) struct SankeyRender {
    pub(crate) svg: String,
    pub(crate) has_not_run: bool,
    pub(crate) has_skipped: bool,
}

enum HeaderSub {
    Empty,
    Latency(String),
    NotRun,
    Skipped,
}

/// Emits a responsive inline `<svg>` Sankey funnel for the Caseload Sieve along with
/// empty-stage label flags used to render the conditional card rider.
pub(crate) fn render_sankey(model: &ReportModel) -> SankeyRender {
    let f = &model.funnel;
    let corpus = f.corpus_count.filter(|&c| c > 0);
    if f.candidates == 0 && corpus.is_none() {
        return SankeyRender {
            svg: "<p class=\"sub\">No candidate canons matched in this Caseload.</p>".to_string(),
            has_not_run: false,
            has_skipped: false,
        };
    }
    let cols = SankeyColumns {
        has_corpus: corpus.is_some(),
        has_classify: f.classify_forwarded.is_some(),
    };
    let max_val = corpus.unwrap_or(f.candidates).max(f.candidates).max(1) as f64;
    let bh = |v: usize| -> f64 {
        if v == 0 {
            0.0
        } else {
            (MAX_BAR_H * (v as f64 / max_val).sqrt()).max(MIN_BAR_H)
        }
    };
    let mut graph = build_sankey_graph(model, cols);
    let (col_x, view_w): (&[f64], f64) = match (cols.has_corpus, cols.has_classify) {
        (true, true) => (&SEVEN_COL_X, SEVEN_COL_VIEWBOX_W),
        (true, false) | (false, true) => (&CORPUS_COL_X, CORPUS_VIEWBOX_W),
        (false, false) => (&LEGACY_COL_X, LEGACY_VIEWBOX_W),
    };
    let view_h = layout_sankey_columns(&mut graph.nodes, col_x.len(), cols.has_corpus, bh);
    let node_w = 14.0_f64;

    let mut svg = format!(
        "<svg viewBox=\"0 0 {view_w:.0} {view_h:.0}\" role=\"img\" aria-label=\"Caseload Sieve Sankey\">"
    );
    let (has_not_run, has_skipped) =
        write_sankey_headers(&mut svg, &graph.nodes, col_x, node_w, model, cols);
    write_sankey_links(&mut svg, &graph.nodes, &graph.links, col_x, node_w, bh);
    write_sankey_nodes(&mut svg, &graph.nodes, col_x, node_w);
    svg.push_str("</svg>");
    SankeyRender {
        svg,
        has_not_run,
        has_skipped,
    }
}

#[cfg(test)]
pub(crate) fn render_sankey_svg(model: &ReportModel) -> String {
    render_sankey(model).svg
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

fn write_sankey_headers(
    svg: &mut String,
    nodes: &[SankeyNode],
    col_x: &[f64],
    node_w: f64,
    model: &ReportModel,
    cols: SankeyColumns,
) -> (bool, bool) {
    let stage_time = |st: PipelineStage| -> Option<String> {
        model
            .telemetry
            .as_ref()
            .and_then(|t| t.stages.iter().find(|s| s.stage == st))
            .map(|s| format_ms(s.duration_ms))
    };
    let ex = model.executed_stages;
    let mut specs: Vec<(&str, Option<(PipelineStage, bool)>)> = Vec::with_capacity(col_x.len());
    if cols.has_corpus {
        specs.push(("corpus", None));
    }
    specs.push(("discover", Some((PipelineStage::Discover, ex.discover))));
    if cols.has_classify {
        specs.push(("classify", Some((PipelineStage::Classify, ex.classify))));
    }
    specs.extend([
        ("docket", Some((PipelineStage::Docket, ex.docket))),
        ("admit", Some((PipelineStage::Admit, ex.admit))),
        ("vet", Some((PipelineStage::Vet, ex.vet))),
        ("audit", Some((PipelineStage::Audit, ex.audit))),
    ]);

    let last_idx = specs.len().saturating_sub(1);
    let mut has_not_run = false;
    let mut has_skipped = false;

    for (idx, (name, stage_meta)) in specs.iter().enumerate() {
        let (tx, anchor) = if idx == 0 {
            (col_x[idx], "start")
        } else if idx == last_idx {
            (col_x[idx] + node_w, "end")
        } else {
            (col_x[idx] + node_w / 2.0, "middle")
        };
        let _ = write!(
            svg,
            "<text x=\"{tx:.1}\" y=\"14\" text-anchor=\"{anchor}\" fill=\"var(--fg)\" font-size=\"11.5\" font-weight=\"600\" font-family=\"ui-monospace,monospace\">{name}</text>"
        );

        let sub = match *stage_meta {
            None => HeaderSub::Empty,
            Some((st, executed)) => {
                let has_work = nodes.iter().any(|n| n.col == idx && n.val > 0);
                if has_work {
                    stage_time(st).map_or(HeaderSub::Empty, HeaderSub::Latency)
                } else if executed {
                    has_skipped = true;
                    HeaderSub::Skipped
                } else {
                    has_not_run = true;
                    HeaderSub::NotRun
                }
            }
        };

        match sub {
            HeaderSub::Empty => {}
            HeaderSub::Latency(ms) => {
                let _ = write!(
                    svg,
                    "<text x=\"{tx:.1}\" y=\"27\" text-anchor=\"{anchor}\" fill=\"var(--muted)\" font-size=\"10\" font-family=\"ui-monospace,monospace\">{ms}</text>"
                );
            }
            HeaderSub::NotRun => {
                let _ = write!(
                    svg,
                    "<text x=\"{tx:.1}\" y=\"27\" text-anchor=\"{anchor}\" fill=\"var(--muted)\" font-size=\"10\" font-family=\"ui-monospace,monospace\"><title>Stage was not scheduled in this invocation</title>not run</text>"
                );
            }
            HeaderSub::Skipped => {
                let _ = write!(
                    svg,
                    "<text x=\"{tx:.1}\" y=\"27\" text-anchor=\"{anchor}\" fill=\"var(--muted)\" font-size=\"10\" font-family=\"ui-monospace,monospace\"><title>Stage had no cases to process because upstream stages pruned or cleared all candidates</title>skipped</text>"
                );
            }
        }
    }

    (has_not_run, has_skipped)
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
    use crate::report::model::{ExecutedStages, FunnelCounts, ReportModel, StageThresholds};
    use std::collections::BTreeMap;

    fn all_executed_stages() -> ExecutedStages {
        ExecutedStages {
            discover: true,
            classify: false,
            docket: true,
            admit: true,
            vet: true,
            trial: false,
            audit: true,
        }
    }

    fn model_with_funnel(funnel: FunnelCounts) -> ReportModel {
        ReportModel {
            pr_title: None,
            verdict_status: None,
            verdict_summary: None,
            exhibit_columns: Vec::new(),
            diff_patches: BTreeMap::new(),
            modified_files: 1,
            thresholds: StageThresholds::default(),
            executed_stages: all_executed_stages(),
            funnel,
            canons: Vec::new(),
            classification: None,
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
            .filter(|(x, _, _)| (*x - LEGACY_COL_X[4]).abs() < 0.5)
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
        assert!(svg.contains("prima facie compliant"));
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
            .filter(|(x, _, _)| (*x - LEGACY_COL_X[4]).abs() < 0.5)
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
                ..FunnelCounts::default()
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
                ..FunnelCounts::default()
            },
            // All 5 vet bars populated simultaneously (24-case truth table)
            FunnelCounts {
                corpus_count: Some(30),
                untriggered: Some(6),
                candidates: 24,
                docketed: 24,
                admitted_cases: 24,
                admitted_exhibits: 24,
                vetted: 18,
                contested: 6,
                vet_insufficient_evidence: 2,
                vet_unverified_exception: 4,
                vet_prima_facie_compliant: 3,
                vet_exception_satisfied: 3,
                vet_de_facto_compliant: 12,
                audit_passed: 3,
                audit_failed: 3,
                audit_insufficient_passed: 1,
                audit_insufficient_failed: 1,
                audit_exception_passed: 2,
                audit_exception_failed: 2,
                ..FunnelCounts::default()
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
            ..FunnelCounts::default()
        });
        let svg = render_sankey_svg(&model);
        let (view_w, _) = extract_viewbox(&svg);
        assert!((view_w - CORPUS_VIEWBOX_W).abs() < 0.5);
        assert!(svg.contains(">corpus<"));
        assert!(!svg.contains(">0 tok<"));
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

    #[test]
    fn test_sankey_renders_five_vet_bars_with_semantic_colors_and_split_audit_links() {
        let model = model_with_funnel(FunnelCounts {
            candidates: 24,
            docketed: 24,
            admitted_cases: 24,
            admitted_exhibits: 24,
            vetted: 18,
            contested: 6,
            vet_insufficient_evidence: 2,
            vet_unverified_exception: 4,
            vet_prima_facie_compliant: 3,
            vet_exception_satisfied: 3,
            vet_de_facto_compliant: 12,
            audit_passed: 3,
            audit_failed: 3,
            audit_insufficient_passed: 1,
            audit_insufficient_failed: 1,
            audit_exception_passed: 2,
            audit_exception_failed: 2,
            ..FunnelCounts::default()
        });
        let svg = render_sankey_svg(&model);
        assert_no_vertical_overlap(&svg);

        let vet_rects: Vec<_> = extract_svg_rects(&svg)
            .into_iter()
            .filter(|(x, _, _)| (*x - LEGACY_COL_X[3]).abs() < 0.5)
            .collect();
        assert_eq!(vet_rects.len(), 5, "all 5 vet bars should render");

        for label in [
            "insufficient evidence",
            "unverified exception",
            "prima facie compliant",
            "exception satisfied",
            "de facto compliant",
        ] {
            assert!(svg.contains(label), "missing vet bar label '{label}'");
        }
        assert!(svg.contains("fill=\"var(--chart-1)\""));
        assert!(svg.contains("fill=\"var(--warning)\""));
        assert!(svg.contains("fill=\"var(--success)\""));

        for tip in [
            "1 insufficient-evidence trial(s) failed compliance",
            "1 insufficient-evidence trial(s) passed compliance",
            "2 unverified-exception trial(s) failed compliance",
            "2 unverified-exception trial(s) passed compliance",
        ] {
            assert!(svg.contains(tip), "missing split audit ribbon '{tip}'");
        }
    }

    #[test]
    fn test_sankey_omits_zero_count_vet_bars_dynamically() {
        let model = model_with_funnel(FunnelCounts {
            candidates: 5,
            docketed: 5,
            admitted_cases: 5,
            admitted_exhibits: 5,
            vetted: 3,
            contested: 2,
            vet_insufficient_evidence: 0,
            vet_unverified_exception: 2,
            vet_prima_facie_compliant: 0,
            vet_exception_satisfied: 0,
            vet_de_facto_compliant: 3,
            audit_passed: 1,
            audit_failed: 1,
            audit_insufficient_passed: 0,
            audit_insufficient_failed: 0,
            audit_exception_passed: 1,
            audit_exception_failed: 1,
            ..FunnelCounts::default()
        });
        let svg = render_sankey_svg(&model);
        assert_no_vertical_overlap(&svg);

        let vet_rects: Vec<_> = extract_svg_rects(&svg)
            .into_iter()
            .filter(|(x, _, _)| (*x - LEGACY_COL_X[3]).abs() < 0.5)
            .collect();
        assert_eq!(vet_rects.len(), 2, "only non-zero vet bars should render");
        assert!(svg.contains("unverified exception"));
        assert!(svg.contains("de facto compliant"));
        assert!(!svg.contains("insufficient evidence"));
        assert!(!svg.contains("prima facie compliant"));
        assert!(!svg.contains("exception satisfied"));
    }

    mod empty_stage_labels {
        use super::*;
        use crate::report::telemetry_join::{StageTiming, TelemetrySummary};

        #[test]
        fn test_sankey_labels_not_run_for_partial_caseloads() {
            let mut docket_only = model_with_funnel(FunnelCounts {
                candidates: 4,
                docketed: 2,
                dismissed: 2,
                ..FunnelCounts::default()
            });
            docket_only.executed_stages = ExecutedStages {
                discover: true,
                classify: false,
                docket: true,
                admit: false,
                vet: false,
                trial: false,
                audit: false,
            };
            let rendered = render_sankey(&docket_only);
            assert!(rendered.has_not_run);
            assert!(!rendered.has_skipped);
            assert_eq!(rendered.svg.matches(">not run</text>").count(), 3);
            assert!(!rendered.svg.contains(">skipped</text>"));

            let mut admit_only = model_with_funnel(FunnelCounts {
                candidates: 4,
                docketed: 2,
                dismissed: 2,
                admitted_cases: 2,
                admitted_exhibits: 3,
                ..FunnelCounts::default()
            });
            admit_only.executed_stages = ExecutedStages {
                discover: true,
                classify: false,
                docket: true,
                admit: true,
                vet: false,
                trial: false,
                audit: false,
            };
            let rendered = render_sankey(&admit_only);
            assert!(rendered.has_not_run);
            assert!(!rendered.has_skipped);
            assert_eq!(rendered.svg.matches(">not run</text>").count(), 2);

            let mut vet_only = model_with_funnel(FunnelCounts {
                candidates: 4,
                docketed: 2,
                dismissed: 2,
                admitted_cases: 2,
                admitted_exhibits: 3,
                vetted: 1,
                contested: 1,
                vet_prima_facie_compliant: 1,
                vet_insufficient_evidence: 1,
                ..FunnelCounts::default()
            });
            vet_only.executed_stages = ExecutedStages {
                discover: true,
                classify: false,
                docket: true,
                admit: true,
                vet: true,
                trial: false,
                audit: false,
            };
            let rendered = render_sankey(&vet_only);
            assert!(rendered.has_not_run);
            assert!(!rendered.has_skipped);
            assert_eq!(rendered.svg.matches(">not run</text>").count(), 1);
            assert!(rendered.svg.contains(
                "<title>Stage was not scheduled in this invocation</title>not run</text>"
            ));
        }

        #[test]
        fn test_sankey_labels_skipped_when_upstream_prunes_all_and_overrides_telemetry() {
            let mut model = model_with_funnel(FunnelCounts {
                candidates: 3,
                docketed: 2,
                dismissed: 1,
                admitted_cases: 2,
                admitted_exhibits: 2,
                vetted: 2,
                vet_prima_facie_compliant: 2,
                ..FunnelCounts::default()
            });
            model.executed_stages = all_executed_stages();
            model.telemetry = Some(TelemetrySummary {
                total_duration_ms: 420,
                total_completion_tokens: 0,
                total_tokens: 100,
                stages: vec![
                    StageTiming {
                        stage: PipelineStage::Vet,
                        start_offset_ms: 0,
                        duration_ms: 419,
                        prompt_tokens: 100,
                        completion_tokens: 0,
                        reasoning_tokens: 0,
                        total_tokens: 100,
                        call_count: 2,
                    },
                    StageTiming {
                        stage: PipelineStage::Audit,
                        start_offset_ms: 419,
                        duration_ms: 0,
                        prompt_tokens: 0,
                        completion_tokens: 0,
                        reasoning_tokens: 0,
                        total_tokens: 0,
                        call_count: 0,
                    },
                ],
            });

            let rendered = render_sankey(&model);
            assert!(!rendered.has_not_run);
            assert!(rendered.has_skipped);
            assert!(rendered.svg.contains(">419ms</text>"));
            assert!(rendered.svg.contains(
                "<title>Stage had no cases to process because upstream stages pruned or cleared all candidates</title>skipped</text>"
            ));
            assert!(!rendered.svg.contains(">0ms</text>"));
        }

        #[test]
        fn test_sankey_labels_both_skipped_and_not_run() {
            let mut model = model_with_funnel(FunnelCounts {
                candidates: 3,
                docketed: 0,
                dismissed: 3,
                ..FunnelCounts::default()
            });
            model.executed_stages = ExecutedStages {
                discover: true,
                classify: false,
                docket: true,
                admit: true,
                vet: true,
                trial: false,
                audit: false,
            };
            let rendered = render_sankey(&model);
            assert!(rendered.has_skipped);
            assert!(rendered.has_not_run);
            assert_eq!(rendered.svg.matches(">skipped</text>").count(), 2);
            assert_eq!(rendered.svg.matches(">not run</text>").count(), 1);
        }

        #[test]
        fn test_sankey_labels_legacy_no_vet_caseload_and_full_audit_run() {
            let mut legacy = model_with_funnel(FunnelCounts {
                candidates: 2,
                docketed: 1,
                dismissed: 1,
                admitted_cases: 1,
                admitted_exhibits: 1,
                audit_passed: 1,
                ..FunnelCounts::default()
            });
            legacy.executed_stages = ExecutedStages {
                discover: true,
                classify: false,
                docket: true,
                admit: true,
                vet: false,
                trial: false,
                audit: true,
            };
            let rendered = render_sankey(&legacy);
            assert!(rendered.has_not_run);
            assert!(!rendered.has_skipped);
            assert_eq!(rendered.svg.matches(">not run</text>").count(), 1);

            let full = model_with_funnel(FunnelCounts {
                candidates: 2,
                docketed: 1,
                dismissed: 1,
                admitted_cases: 1,
                admitted_exhibits: 1,
                contested: 1,
                vet_insufficient_evidence: 1,
                audit_passed: 1,
                audit_insufficient_passed: 1,
                ..FunnelCounts::default()
            });
            let rendered_full = render_sankey(&full);
            assert!(!rendered_full.has_not_run);
            assert!(!rendered_full.has_skipped);
            assert!(!rendered_full.svg.contains(">not run</text>"));
            assert!(!rendered_full.svg.contains(">skipped</text>"));
        }
    }

    mod classify_column {
        use super::*;
        use crate::report::telemetry_join::{StageTiming, TelemetrySummary};

        fn header_anchor<'a>(svg: &'a str, label: &str) -> Option<&'a str> {
            let suffix = format!(">{label}</text>");
            let end = svg.find(&suffix)?;
            let start = svg[..end].rfind("<text ")?;
            let tag = &svg[start..end];
            let anchor_key = "text-anchor=\"";
            let a_start = tag.find(anchor_key)? + anchor_key.len();
            let a_end = tag[a_start..].find('"')? + a_start;
            Some(&tag[a_start..a_end])
        }

        #[test]
        fn test_sankey_renders_seven_columns_when_corpus_and_classify_active() {
            let mut model = model_with_funnel(FunnelCounts {
                corpus_count: Some(20),
                untriggered: Some(15),
                candidates: 5,
                classify_forwarded: Some(4),
                classify_pruned: Some(1),
                docketed: 3,
                dismissed: 1,
                admitted_cases: 3,
                admitted_exhibits: 4,
                vetted: 2,
                contested: 1,
                vet_prima_facie_compliant: 2,
                vet_insufficient_evidence: 1,
                audit_passed: 1,
                audit_insufficient_passed: 1,
                ..FunnelCounts::default()
            });
            model.executed_stages.classify = true;
            model.telemetry = Some(TelemetrySummary {
                total_duration_ms: 300,
                total_completion_tokens: 0,
                total_tokens: 1855,
                stages: vec![StageTiming {
                    stage: PipelineStage::Classify,
                    start_offset_ms: 10,
                    duration_ms: 177,
                    prompt_tokens: 1855,
                    completion_tokens: 0,
                    reasoning_tokens: 0,
                    total_tokens: 1855,
                    call_count: 3,
                }],
            });

            let rendered = render_sankey(&model);
            let (w, _h) = extract_viewbox(&rendered.svg);
            assert!(w > CORPUS_VIEWBOX_W);
            assert_eq!(header_anchor(&rendered.svg, "corpus"), Some("start"));
            assert_eq!(header_anchor(&rendered.svg, "discover"), Some("middle"));
            assert_eq!(header_anchor(&rendered.svg, "classify"), Some("middle"));
            assert_eq!(header_anchor(&rendered.svg, "audit"), Some("end"));
            assert!(rendered.svg.contains(">177ms</text>"));
            assert!(rendered.svg.contains(">forwarded<"));
            assert!(rendered.svg.contains(">pruned<"));
            assert!(
                rendered
                    .svg
                    .contains("4 candidate(s) forwarded by classify (threshold 0.50)")
            );
            assert!(
                rendered
                    .svg
                    .contains("1 candidate(s) pruned by semantic-class: rules (threshold 0.50)")
            );
        }

        #[test]
        fn test_sankey_omits_classify_column_when_skipped_or_absent() {
            let model = model_with_funnel(FunnelCounts {
                corpus_count: Some(20),
                untriggered: Some(15),
                candidates: 5,
                docketed: 3,
                dismissed: 2,
                admitted_cases: 3,
                admitted_exhibits: 4,
                vetted: 3,
                vet_prima_facie_compliant: 3,
                ..FunnelCounts::default()
            });
            let rendered = render_sankey(&model);
            assert_eq!(header_anchor(&rendered.svg, "classify"), None);
            assert!(!rendered.svg.contains(">forwarded<"));
            assert!(!rendered.svg.contains(">pruned<"));
        }

        #[test]
        fn test_sankey_renders_six_columns_when_classify_active_without_corpus() {
            let mut model = model_with_funnel(FunnelCounts {
                candidates: 4,
                classify_forwarded: Some(0),
                classify_pruned: Some(4),
                ..FunnelCounts::default()
            });
            model.executed_stages.classify = true;
            let rendered = render_sankey(&model);
            assert_eq!(header_anchor(&rendered.svg, "corpus"), None);
            assert_eq!(header_anchor(&rendered.svg, "discover"), Some("start"));
            assert_eq!(header_anchor(&rendered.svg, "classify"), Some("middle"));
            assert!(rendered.svg.contains(">pruned<"));
            assert!(rendered.has_skipped);
        }
    }
}
