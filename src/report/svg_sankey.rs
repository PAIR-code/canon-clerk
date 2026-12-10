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

struct SankeyNode {
    col: usize,
    y: f64,
    val: usize,
    label: String,
    sub: String,
    color: &'static str,
    muted: bool,
}

struct SankeyLink {
    src: usize,
    dst: usize,
    val: usize,
    color: &'static str,
    muted: bool,
    tip: String,
}

/// Emits a responsive inline `<svg>` Sankey funnel for the Caseload Sieve.
pub(crate) fn render_sankey_svg(model: &ReportModel) -> String {
    let f = &model.funnel;
    if f.candidates == 0 {
        return "<p class=\"sub\">No candidate canons matched in this Caseload.</p>".to_string();
    }
    let (nodes, links) = build_sankey_graph(model);
    let max_val = f.candidates.max(1) as f64;
    let scale = 175.0 / max_val;
    let bh = |v: usize| -> f64 { (v as f64 * scale).max(10.0) };
    let col_x = [16.0_f64, 188.0, 360.0, 532.0, 706.0];
    let node_w = 14.0_f64;

    let mut svg = String::from(
        "<svg viewBox=\"0 0 740 292\" role=\"img\" aria-label=\"Caseload Sieve Sankey\">",
    );
    write_sankey_headers(&mut svg, &col_x, node_w, model);
    write_sankey_links(&mut svg, &nodes, &links, &col_x, node_w, bh);
    write_sankey_nodes(&mut svg, &nodes, &col_x, node_w, bh);
    svg.push_str("</svg>");
    svg
}

fn build_sankey_graph(model: &ReportModel) -> (Vec<SankeyNode>, Vec<SankeyLink>) {
    (build_sankey_nodes(model), build_sankey_links(model))
}

fn build_sankey_nodes(model: &ReportModel) -> Vec<SankeyNode> {
    let f = &model.funnel;
    let mut nodes = vec![
        sankey_node(
            0,
            44.0,
            f.candidates,
            f.candidates.to_string(),
            "candidates",
            "var(--chart-1)",
            false,
        ),
        sankey_node(
            1,
            42.0,
            f.docketed,
            f.docketed.to_string(),
            "docketed",
            "var(--chart-2)",
            false,
        ),
        sankey_node(
            1,
            128.0,
            f.dismissed,
            f.dismissed.to_string(),
            "dismissed",
            "var(--muted)",
            true,
        ),
        sankey_node(
            2,
            42.0,
            f.admitted_cases,
            f.admitted_cases.to_string(),
            &format!("{} exhibits", f.admitted_exhibits),
            "var(--chart-3)",
            false,
        ),
        sankey_node(
            2,
            128.0,
            f.excluded_cases,
            f.excluded_cases.to_string(),
            "0 exhibits",
            "var(--muted)",
            true,
        ),
        sankey_node(
            3,
            42.0,
            f.contested,
            f.contested.to_string(),
            "contested",
            "var(--warning)",
            false,
        ),
        sankey_node(
            3,
            128.0,
            f.vetted,
            f.vetted.to_string(),
            "vetted",
            "var(--success)",
            false,
        ),
        sankey_node(
            4,
            36.0,
            f.audit_failed,
            format!("{} FAIL", f.audit_failed),
            "violation",
            "var(--error)",
            false,
        ),
        sankey_node(
            4,
            96.0,
            f.audit_passed,
            format!("{} PASS", f.audit_passed),
            "audited",
            "var(--success)",
            false,
        ),
        sankey_node(
            4,
            156.0,
            f.vetted,
            format!("{} PASS", f.vetted),
            "on papers",
            "var(--success)",
            false,
        ),
    ];
    if f.vetted == 0 && f.audit_passed > 0 {
        nodes[8].y = 112.0;
    }
    nodes
}

fn build_sankey_links(model: &ReportModel) -> Vec<SankeyLink> {
    let f = &model.funnel;
    let raw_links = vec![
        (
            0,
            1,
            f.docketed,
            "var(--chart-2)",
            false,
            format!("{} case(s) opened in docket (>= 0.50)", f.docketed),
        ),
        (
            0,
            2,
            f.dismissed,
            "var(--muted)",
            true,
            format!("{} candidate(s) dismissed in docket (< 0.50)", f.dismissed),
        ),
        (
            1,
            3,
            f.admitted_cases,
            "var(--chart-3)",
            false,
            format!(
                "{} active case(s) with {} admitted exhibit(s)",
                f.admitted_cases, f.admitted_exhibits
            ),
        ),
        (
            1,
            4,
            f.excluded_cases,
            "var(--muted)",
            true,
            format!(
                "{} docketed case(s) excluded with 0 admitted exhibits",
                f.excluded_cases
            ),
        ),
        (
            3,
            5,
            f.contested,
            "var(--warning)",
            false,
            format!("{} case(s) contested in vet (< 0.80) -> audit", f.contested),
        ),
        (
            3,
            6,
            f.vetted,
            "var(--success)",
            false,
            format!(
                "{} case(s) cleared on the papers in vet (>= 0.80)",
                f.vetted
            ),
        ),
        (
            5,
            7,
            f.audit_failed,
            "var(--error)",
            false,
            format!("{} contested trial(s) failed compliance", f.audit_failed),
        ),
        (
            5,
            8,
            f.audit_passed,
            "var(--success)",
            false,
            format!("{} contested trial(s) passed compliance", f.audit_passed),
        ),
        (
            6,
            9,
            f.vetted,
            "var(--success)",
            false,
            format!("{} vetted case(s) folded into Pass verdict", f.vetted),
        ),
    ];
    raw_links
        .into_iter()
        .filter(|item| item.2 > 0)
        .map(|(src, dst, val, color, muted, tip)| SankeyLink {
            src,
            dst,
            val,
            color,
            muted,
            tip,
        })
        .collect()
}

fn sankey_node(
    col: usize,
    y: f64,
    val: usize,
    label: String,
    sub: &str,
    color: &'static str,
    muted: bool,
) -> SankeyNode {
    SankeyNode {
        col,
        y,
        val,
        label,
        sub: sub.to_string(),
        color,
        muted,
    }
}

fn write_sankey_headers(svg: &mut String, col_x: &[f64; 5], node_w: f64, model: &ReportModel) {
    let stage_time = |st: PipelineStage| -> String {
        model
            .telemetry
            .as_ref()
            .and_then(|t| t.stages.iter().find(|s| s.stage == st))
            .map(|s| format_ms(s.duration_ms))
            .unwrap_or_default()
    };
    let headers = [
        ("discover", stage_time(PipelineStage::Discover)),
        ("docket", stage_time(PipelineStage::Docket)),
        ("admit", stage_time(PipelineStage::Admit)),
        ("vet", stage_time(PipelineStage::Vet)),
        ("audit", stage_time(PipelineStage::Audit)),
    ];
    for (idx, (name, sub)) in headers.iter().enumerate() {
        let is_last = idx == 4;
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
    col_x: &[f64; 5],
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
        let sum_s: usize = links
            .iter()
            .filter(|l| l.src == link.src)
            .map(|l| l.val)
            .sum();
        let sum_t: usize = links
            .iter()
            .filter(|l| l.dst == link.dst)
            .map(|l| l.val)
            .sum();
        if sum_s == 0 || sum_t == 0 {
            continue;
        }
        let h1 = (link.val as f64 / sum_s as f64) * bh(sn.val);
        let h2 = (link.val as f64 / sum_t as f64) * bh(tn.val);
        let x1 = col_x[sn.col] + node_w;
        let y1 = sn.y + s_off[link.src];
        let x2 = col_x[tn.col];
        let y2 = tn.y + t_off[link.dst];
        s_off[link.src] += h1;
        t_off[link.dst] += h2;
        let cx = (x1 + x2) / 2.0;
        let op = if link.muted { "0.22" } else { "0.42" };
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

fn write_sankey_nodes<F>(
    svg: &mut String,
    nodes: &[SankeyNode],
    col_x: &[f64; 5],
    node_w: f64,
    bh: F,
) where
    F: Fn(usize) -> f64,
{
    for node in nodes {
        if node.val == 0 {
            continue;
        }
        let x = col_x[node.col];
        let h = bh(node.val);
        let op = if node.muted { "0.55" } else { "0.95" };
        let _ = write!(
            svg,
            "<rect x=\"{x:.1}\" y=\"{:.1}\" width=\"{node_w:.1}\" height=\"{h:.1}\" rx=\"3\" fill=\"{}\" opacity=\"{op}\" />",
            node.y, node.color
        );
        let is_last = node.col == 4;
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
