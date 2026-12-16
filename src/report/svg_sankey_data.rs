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

fn push_leading_nodes(nodes: &mut Vec<SankeyNode>, model: &ReportModel, has_corpus: bool) {
    let f = &model.funnel;
    if let Some(corpus) = f.corpus_count.filter(|&n| has_corpus && n > 0) {
        let ut = f
            .untriggered
            .unwrap_or_else(|| corpus.saturating_sub(f.candidates));
        nodes.push(count_node(
            SankeyCol(0),
            corpus,
            "canons",
            SankeyColor::Active,
        ));
        nodes.push(count_node(
            SankeyCol(1),
            f.candidates,
            "candidates",
            SankeyColor::Active,
        ));
        nodes.push(count_node(
            SankeyCol(1),
            ut,
            "un-triggered",
            SankeyColor::Muted,
        ));
    } else {
        nodes.push(count_node(
            SankeyCol(0),
            f.candidates,
            "candidates",
            SankeyColor::Active,
        ));
    }
}

pub(super) fn build_sankey_nodes(model: &ReportModel, has_corpus: bool) -> Vec<SankeyNode> {
    let f = &model.funnel;
    let vb = resolve_vet_buckets(f);
    let c = usize::from(has_corpus);
    let mut nodes = Vec::with_capacity(if has_corpus { 14 } else { 12 });
    push_leading_nodes(&mut nodes, model, has_corpus);
    let adm_sub = format!("{} exhibits", f.admitted_exhibits);
    nodes.extend([
        count_node(
            SankeyCol(1 + c),
            f.docketed,
            "docketed",
            SankeyColor::Active,
        ),
        count_node(
            SankeyCol(1 + c),
            f.dismissed,
            "dismissed",
            SankeyColor::Muted,
        ),
        count_node(
            SankeyCol(2 + c),
            f.admitted_cases,
            &adm_sub,
            SankeyColor::Active,
        ),
        count_node(
            SankeyCol(2 + c),
            f.excluded_cases,
            "0 exhibits",
            SankeyColor::Muted,
        ),
        count_node(
            SankeyCol(3 + c),
            vb.insufficient_evidence,
            "insufficient evidence",
            SankeyColor::Active,
        ),
        count_node(
            SankeyCol(3 + c),
            vb.unverified_exception,
            "unverified exception",
            SankeyColor::Warn,
        ),
        count_node(
            SankeyCol(3 + c),
            vb.prima_facie_compliant,
            "prima facie compliant",
            SankeyColor::Pass,
        ),
        count_node(
            SankeyCol(3 + c),
            vb.exception_satisfied,
            "exception satisfied",
            SankeyColor::Pass,
        ),
        count_node(
            SankeyCol(3 + c),
            vb.de_facto_compliant,
            "de facto compliant",
            SankeyColor::Pass,
        ),
        sankey_node(
            SankeyCol(4 + c),
            f.audit_failed,
            format!("{} FAIL", f.audit_failed),
            "violation",
            SankeyColor::Fail,
        ),
        sankey_node(
            SankeyCol(4 + c),
            f.audit_passed,
            format!("{} PASS", f.audit_passed),
            "audited",
            SankeyColor::Pass,
        ),
    ]);
    nodes
}

fn push_corpus_links(links: &mut Vec<SankeyLink>, f: &FunnelCounts) {
    let Some(corpus) = f.corpus_count.filter(|&n| n > 0) else {
        return;
    };
    let ut = f
        .untriggered
        .unwrap_or_else(|| corpus.saturating_sub(f.candidates));
    links.push(SankeyLink {
        src: 0,
        dst: 1,
        val: f.candidates,
        color: C_ACTIVE,
        tip: format!(
            "{} candidate canon(s) matched in discover (out of {corpus})",
            f.candidates
        ),
    });
    links.push(SankeyLink {
        src: 0,
        dst: 2,
        val: ut,
        color: C_MUTED,
        tip: format!("{ut} canon(s) pruned deterministically in discover (0 tokens)"),
    });
}

fn push_vet_and_audit_links(links: &mut Vec<SankeyLink>, b: usize, vb: &VetSankeyBuckets) {
    links.extend([
        SankeyLink {
            src: b + 3,
            dst: b + 5,
            val: vb.insufficient_evidence,
            color: C_ACTIVE,
            tip: format!(
                "{} case(s) contested in vet (insufficient evidence) -> audit",
                vb.insufficient_evidence
            ),
        },
        SankeyLink {
            src: b + 3,
            dst: b + 6,
            val: vb.unverified_exception,
            color: C_WARN,
            tip: format!(
                "{} case(s) contested in vet (unverified exception) -> audit",
                vb.unverified_exception
            ),
        },
        SankeyLink {
            src: b + 3,
            dst: b + 7,
            val: vb.prima_facie_compliant,
            color: C_PASS,
            tip: format!(
                "{} case(s) cleared in vet (prima facie compliant)",
                vb.prima_facie_compliant
            ),
        },
        SankeyLink {
            src: b + 3,
            dst: b + 8,
            val: vb.exception_satisfied,
            color: C_PASS,
            tip: format!(
                "{} case(s) cleared in vet (exception satisfied)",
                vb.exception_satisfied
            ),
        },
        SankeyLink {
            src: b + 3,
            dst: b + 9,
            val: vb.de_facto_compliant,
            color: C_PASS,
            tip: format!(
                "{} case(s) cleared in vet (de facto compliant: construct absent)",
                vb.de_facto_compliant
            ),
        },
        SankeyLink {
            src: b + 5,
            dst: b + 10,
            val: vb.insuff_failed,
            color: C_FAIL,
            tip: format!(
                "{} insufficient-evidence trial(s) failed compliance",
                vb.insuff_failed
            ),
        },
        SankeyLink {
            src: b + 5,
            dst: b + 11,
            val: vb.insuff_passed,
            color: C_PASS,
            tip: format!(
                "{} insufficient-evidence trial(s) passed compliance",
                vb.insuff_passed
            ),
        },
        SankeyLink {
            src: b + 6,
            dst: b + 10,
            val: vb.exc_failed,
            color: C_FAIL,
            tip: format!(
                "{} unverified-exception trial(s) failed compliance",
                vb.exc_failed
            ),
        },
        SankeyLink {
            src: b + 6,
            dst: b + 11,
            val: vb.exc_passed,
            color: C_PASS,
            tip: format!(
                "{} unverified-exception trial(s) passed compliance",
                vb.exc_passed
            ),
        },
    ]);
}

pub(super) fn build_sankey_links(model: &ReportModel, has_corpus: bool) -> Vec<SankeyLink> {
    let f = &model.funnel;
    let vb = resolve_vet_buckets(f);
    let mut links = Vec::with_capacity(if has_corpus { 15 } else { 13 });
    if has_corpus {
        push_corpus_links(&mut links, f);
    }
    let (cand, b) = if has_corpus { (1, 2) } else { (0, 0) };
    links.extend([
        SankeyLink {
            src: cand,
            dst: b + 1,
            val: f.docketed,
            color: C_ACTIVE,
            tip: format!("{} case(s) opened in docket (>= 0.50)", f.docketed),
        },
        SankeyLink {
            src: cand,
            dst: b + 2,
            val: f.dismissed,
            color: C_MUTED,
            tip: format!("{} candidate(s) dismissed in docket (< 0.50)", f.dismissed),
        },
        SankeyLink {
            src: b + 1,
            dst: b + 3,
            val: f.admitted_cases,
            color: C_ACTIVE,
            tip: format!(
                "{} active case(s) with {} admitted exhibit(s)",
                f.admitted_cases, f.admitted_exhibits
            ),
        },
        SankeyLink {
            src: b + 1,
            dst: b + 4,
            val: f.excluded_cases,
            color: C_MUTED,
            tip: format!(
                "{} docketed case(s) excluded with 0 admitted exhibits",
                f.excluded_cases
            ),
        },
    ]);
    push_vet_and_audit_links(&mut links, b, &vb);
    links.retain(|l| l.val > 0);
    links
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
