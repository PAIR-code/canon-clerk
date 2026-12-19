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

//! Pure graph construction (nodes, links, and 5-way `vet` bucket projection) for the
//! Caseload Sieve SVG Sankey diagram.

use super::model::{FunnelCounts, ReportModel};

pub(super) const C_ACTIVE: &str = "var(--chart-1)";
pub(super) const C_WARN: &str = "var(--warning)";
pub(super) const C_MUTED: &str = "var(--muted)";
pub(super) const C_PASS: &str = "var(--success)";
pub(super) const C_FAIL: &str = "var(--error)";

#[derive(Clone, Copy)]
struct SankeyCol(usize);

#[derive(Clone, Copy)]
enum SankeyColor {
    Active,
    Warn,
    Muted,
    Pass,
    Fail,
}

impl SankeyColor {
    const fn css(self) -> &'static str {
        match self {
            Self::Active => C_ACTIVE,
            Self::Warn => C_WARN,
            Self::Muted => C_MUTED,
            Self::Pass => C_PASS,
            Self::Fail => C_FAIL,
        }
    }
}

pub(super) struct SankeyNode {
    pub(super) col: usize,
    pub(super) y: f64,
    pub(super) h: f64,
    pub(super) val: usize,
    pub(super) label: String,
    pub(super) sub: String,
    pub(super) color: &'static str,
}

pub(super) struct SankeyLink {
    pub(super) src: usize,
    pub(super) dst: usize,
    pub(super) val: usize,
    pub(super) color: &'static str,
    pub(super) tip: String,
}

pub(super) struct SankeyGraph {
    pub(super) nodes: Vec<SankeyNode>,
    pub(super) links: Vec<SankeyLink>,
}

struct VetSankeyBuckets {
    insufficient_evidence: usize,
    unverified_exception: usize,
    prima_facie_compliant: usize,
    exception_satisfied: usize,
    de_facto_compliant: usize,
    insuff_failed: usize,
    insuff_passed: usize,
    exc_failed: usize,
    exc_passed: usize,
}

fn resolve_vet_buckets(f: &FunnelCounts) -> VetSankeyBuckets {
    let contested_sum = f.vet_insufficient_evidence + f.vet_unverified_exception;
    let (insufficient_evidence, unverified_exception) = if contested_sum == 0 && f.contested > 0 {
        (f.contested, 0)
    } else {
        (f.vet_insufficient_evidence, f.vet_unverified_exception)
    };
    let cleared_sum =
        f.vet_prima_facie_compliant + f.vet_exception_satisfied + f.vet_de_facto_compliant;
    let (prima_facie_compliant, exception_satisfied, de_facto_compliant) =
        if cleared_sum == 0 && f.vetted > 0 {
            (f.vetted, 0, 0)
        } else {
            (
                f.vet_prima_facie_compliant,
                f.vet_exception_satisfied,
                f.vet_de_facto_compliant,
            )
        };
    let split_audit_sum = f.audit_insufficient_failed
        + f.audit_insufficient_passed
        + f.audit_exception_failed
        + f.audit_exception_passed;
    let (insuff_failed, insuff_passed, exc_failed, exc_passed) =
        if split_audit_sum == 0 && (f.audit_failed > 0 || f.audit_passed > 0) {
            if unverified_exception > 0 && insufficient_evidence == 0 {
                (0, 0, f.audit_failed, f.audit_passed)
            } else {
                (f.audit_failed, f.audit_passed, 0, 0)
            }
        } else {
            (
                f.audit_insufficient_failed,
                f.audit_insufficient_passed,
                f.audit_exception_failed,
                f.audit_exception_passed,
            )
        };
    VetSankeyBuckets {
        insufficient_evidence,
        unverified_exception,
        prima_facie_compliant,
        exception_satisfied,
        de_facto_compliant,
        insuff_failed,
        insuff_passed,
        exc_failed,
        exc_passed,
    }
}

fn push_node(nodes: &mut Vec<SankeyNode>, node: SankeyNode) -> usize {
    let idx = nodes.len();
    nodes.push(node);
    idx
}

fn link(src: usize, dst: usize, val: usize, color: &'static str, tip: String) -> SankeyLink {
    SankeyLink {
        src,
        dst,
        val,
        color,
        tip,
    }
}

fn push_leading_stage(
    nodes: &mut Vec<SankeyNode>,
    links: &mut Vec<SankeyLink>,
    model: &ReportModel,
    has_corpus: bool,
    has_classify: bool,
) -> (usize, usize) {
    let f = &model.funnel;
    let mut col = 0usize;
    let idx_cand = if let Some(corpus) = f.corpus_count.filter(|&n| has_corpus && n > 0) {
        let ut = f
            .untriggered
            .unwrap_or_else(|| corpus.saturating_sub(f.candidates));
        let idx_corpus = push_node(
            nodes,
            count_node(SankeyCol(col), corpus, "canons", SankeyColor::Active),
        );
        col += 1;
        let cand = push_node(
            nodes,
            count_node(
                SankeyCol(col),
                f.candidates,
                "candidates",
                SankeyColor::Active,
            ),
        );
        let idx_ut = push_node(
            nodes,
            count_node(SankeyCol(col), ut, "un-triggered", SankeyColor::Muted),
        );
        links.push(SankeyLink {
            src: idx_corpus,
            dst: cand,
            val: f.candidates,
            color: C_ACTIVE,
            tip: format!(
                "{} candidate canon(s) matched in discover (out of {corpus})",
                f.candidates
            ),
        });
        links.push(SankeyLink {
            src: idx_corpus,
            dst: idx_ut,
            val: ut,
            color: C_MUTED,
            tip: format!("{ut} canon(s) pruned deterministically in discover (0 tokens)"),
        });
        cand
    } else {
        push_node(
            nodes,
            count_node(
                SankeyCol(col),
                f.candidates,
                "candidates",
                SankeyColor::Active,
            ),
        )
    };

    if !has_classify {
        return (idx_cand, col + 1);
    }

    col += 1;
    let fwd = f.classify_forwarded.unwrap_or(0);
    let pruned = f.classify_pruned.unwrap_or(0);
    let idx_fwd = push_node(
        nodes,
        count_node(SankeyCol(col), fwd, "forwarded", SankeyColor::Active),
    );
    let idx_pruned = push_node(
        nodes,
        count_node(SankeyCol(col), pruned, "pruned", SankeyColor::Muted),
    );
    let cls_thresh = model.thresholds.classify;
    links.push(SankeyLink {
        src: idx_cand,
        dst: idx_fwd,
        val: fwd,
        color: C_ACTIVE,
        tip: format!("{fwd} candidate(s) forwarded by classify (threshold {cls_thresh:.2})"),
    });
    links.push(SankeyLink {
        src: idx_cand,
        dst: idx_pruned,
        val: pruned,
        color: C_MUTED,
        tip: format!(
            "{pruned} candidate(s) pruned by semantic-class: rules (threshold {cls_thresh:.2})"
        ),
    });
    (idx_fwd, col + 1)
}

fn push_docket_admit_stage(
    nodes: &mut Vec<SankeyNode>,
    links: &mut Vec<SankeyLink>,
    model: &ReportModel,
    docket_src: usize,
    col: usize,
) -> (usize, usize) {
    let f = &model.funnel;
    let idx_docketed = push_node(
        nodes,
        count_node(SankeyCol(col), f.docketed, "docketed", SankeyColor::Active),
    );
    let idx_dismissed = push_node(
        nodes,
        count_node(SankeyCol(col), f.dismissed, "dismissed", SankeyColor::Muted),
    );
    let adm_col = col + 1;
    let adm_sub = format!("{} exhibits", f.admitted_exhibits);
    let idx_admitted = push_node(
        nodes,
        count_node(
            SankeyCol(adm_col),
            f.admitted_cases,
            &adm_sub,
            SankeyColor::Active,
        ),
    );
    let idx_excluded = push_node(
        nodes,
        count_node(
            SankeyCol(adm_col),
            f.excluded_cases,
            "0 exhibits",
            SankeyColor::Muted,
        ),
    );
    let dk_thresh = model.thresholds.docket;
    links.extend([
        link(
            docket_src,
            idx_docketed,
            f.docketed,
            C_ACTIVE,
            format!(
                "{} case(s) opened in docket (>= {dk_thresh:.2})",
                f.docketed
            ),
        ),
        link(
            docket_src,
            idx_dismissed,
            f.dismissed,
            C_MUTED,
            format!(
                "{} candidate(s) dismissed in docket (< {dk_thresh:.2})",
                f.dismissed
            ),
        ),
        link(
            idx_docketed,
            idx_admitted,
            f.admitted_cases,
            C_ACTIVE,
            format!(
                "{} active case(s) with {} admitted exhibit(s)",
                f.admitted_cases, f.admitted_exhibits
            ),
        ),
        link(
            idx_docketed,
            idx_excluded,
            f.excluded_cases,
            C_MUTED,
            format!(
                "{} docketed case(s) excluded with 0 admitted exhibits",
                f.excluded_cases
            ),
        ),
    ]);
    (idx_admitted, adm_col + 1)
}

fn push_vet_audit_stage(
    nodes: &mut Vec<SankeyNode>,
    links: &mut Vec<SankeyLink>,
    f: &FunnelCounts,
    idx_admitted: usize,
    vet_col: usize,
) {
    let vb = resolve_vet_buckets(f);
    let vet_specs = [
        (
            vb.insufficient_evidence,
            "insufficient evidence",
            SankeyColor::Active,
            "case(s) contested in vet (insufficient evidence) -> audit",
        ),
        (
            vb.unverified_exception,
            "unverified exception",
            SankeyColor::Warn,
            "case(s) contested in vet (unverified exception) -> audit",
        ),
        (
            vb.prima_facie_compliant,
            "prima facie compliant",
            SankeyColor::Pass,
            "case(s) cleared in vet (prima facie compliant)",
        ),
        (
            vb.exception_satisfied,
            "exception satisfied",
            SankeyColor::Pass,
            "case(s) cleared in vet (exception satisfied)",
        ),
        (
            vb.de_facto_compliant,
            "de facto compliant",
            SankeyColor::Pass,
            "case(s) cleared in vet (de facto compliant: construct absent)",
        ),
    ];
    let mut vet_idxs = [0usize; 5];
    for (slot, (val, sub, color, tip_suffix)) in vet_idxs.iter_mut().zip(vet_specs) {
        *slot = push_node(nodes, count_node(SankeyCol(vet_col), val, sub, color));
        links.push(link(
            idx_admitted,
            *slot,
            val,
            color.css(),
            format!("{val} {tip_suffix}"),
        ));
    }
    let audit_col = vet_col + 1;
    let idx_fail = push_node(
        nodes,
        sankey_node(
            SankeyCol(audit_col),
            f.audit_failed,
            format!("{} FAIL", f.audit_failed),
            "violation",
            SankeyColor::Fail,
        ),
    );
    let idx_pass = push_node(
        nodes,
        sankey_node(
            SankeyCol(audit_col),
            f.audit_passed,
            format!("{} PASS", f.audit_passed),
            "audited",
            SankeyColor::Pass,
        ),
    );
    let audit_specs = [
        (
            vet_idxs[0],
            idx_fail,
            vb.insuff_failed,
            C_FAIL,
            "insufficient-evidence trial(s) failed compliance",
        ),
        (
            vet_idxs[0],
            idx_pass,
            vb.insuff_passed,
            C_PASS,
            "insufficient-evidence trial(s) passed compliance",
        ),
        (
            vet_idxs[1],
            idx_fail,
            vb.exc_failed,
            C_FAIL,
            "unverified-exception trial(s) failed compliance",
        ),
        (
            vet_idxs[1],
            idx_pass,
            vb.exc_passed,
            C_PASS,
            "unverified-exception trial(s) passed compliance",
        ),
    ];
    for (src, dst, val, color, tip_suffix) in audit_specs {
        links.push(link(src, dst, val, color, format!("{val} {tip_suffix}")));
    }
}

pub(super) fn build_sankey_graph(
    model: &ReportModel,
    has_corpus: bool,
    has_classify: bool,
) -> SankeyGraph {
    let mut nodes = Vec::with_capacity(16);
    let mut links = Vec::with_capacity(18);
    let (docket_src, next_col) =
        push_leading_stage(&mut nodes, &mut links, model, has_corpus, has_classify);
    let (idx_admitted, vet_col) =
        push_docket_admit_stage(&mut nodes, &mut links, model, docket_src, next_col);
    push_vet_audit_stage(&mut nodes, &mut links, &model.funnel, idx_admitted, vet_col);
    links.retain(|l| l.val > 0);
    SankeyGraph { nodes, links }
}

fn count_node(col: SankeyCol, val: usize, sub: &str, color: SankeyColor) -> SankeyNode {
    sankey_node(col, val, val.to_string(), sub, color)
}

fn sankey_node(
    col: SankeyCol,
    val: usize,
    label: String,
    sub: &str,
    color: SankeyColor,
) -> SankeyNode {
    SankeyNode {
        col: col.0,
        y: 0.0,
        h: 0.0,
        val,
        label,
        sub: sub.to_string(),
        color: color.css(),
    }
}
