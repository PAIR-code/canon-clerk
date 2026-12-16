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
        nodes.push(count_node(0, corpus, "canons", C_ACTIVE));
        nodes.push(count_node(1, f.candidates, "candidates", C_ACTIVE));
        nodes.push(count_node(1, ut, "un-triggered", C_MUTED));
    } else {
        nodes.push(count_node(0, f.candidates, "candidates", C_ACTIVE));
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
        count_node(1 + c, f.docketed, "docketed", C_ACTIVE),
        count_node(1 + c, f.dismissed, "dismissed", C_MUTED),
        count_node(2 + c, f.admitted_cases, &adm_sub, C_ACTIVE),
        count_node(2 + c, f.excluded_cases, "0 exhibits", C_MUTED),
        count_node(
            3 + c,
            vb.insufficient_evidence,
            "insufficient evidence",
            C_ACTIVE,
        ),
        count_node(
            3 + c,
            vb.unverified_exception,
            "unverified exception",
            C_WARN,
        ),
        count_node(
            3 + c,
            vb.prima_facie_compliant,
            "prima facie compliant",
            C_PASS,
        ),
        count_node(3 + c, vb.exception_satisfied, "exception satisfied", C_PASS),
        count_node(3 + c, vb.de_facto_compliant, "de facto compliant", C_PASS),
        sankey_node(
            4 + c,
            f.audit_failed,
            format!("{} FAIL", f.audit_failed),
            "violation",
            C_FAIL,
        ),
        sankey_node(
            4 + c,
            f.audit_passed,
            format!("{} PASS", f.audit_passed),
            "audited",
            C_PASS,
        ),
    ]);
    nodes
}

fn push_corpus_links(
    specs: &mut Vec<(usize, usize, usize, &'static str, String)>,
    f: &FunnelCounts,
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

fn push_vet_and_audit_links(
    specs: &mut Vec<(usize, usize, usize, &'static str, String)>,
    b: usize,
    vb: &VetSankeyBuckets,
) {
    specs.extend([
        (
            b + 3,
            b + 5,
            vb.insufficient_evidence,
            C_ACTIVE,
            format!(
                "{} case(s) contested in vet (insufficient evidence) -> audit",
                vb.insufficient_evidence
            ),
        ),
        (
            b + 3,
            b + 6,
            vb.unverified_exception,
            C_WARN,
            format!(
                "{} case(s) contested in vet (unverified exception) -> audit",
                vb.unverified_exception
            ),
        ),
        (
            b + 3,
            b + 7,
            vb.prima_facie_compliant,
            C_PASS,
            format!(
                "{} case(s) cleared in vet (prima facie compliant)",
                vb.prima_facie_compliant
            ),
        ),
        (
            b + 3,
            b + 8,
            vb.exception_satisfied,
            C_PASS,
            format!(
                "{} case(s) cleared in vet (exception satisfied)",
                vb.exception_satisfied
            ),
        ),
        (
            b + 3,
            b + 9,
            vb.de_facto_compliant,
            C_PASS,
            format!(
                "{} case(s) cleared in vet (de facto compliant: construct absent)",
                vb.de_facto_compliant
            ),
        ),
        (
            b + 5,
            b + 10,
            vb.insuff_failed,
            C_FAIL,
            format!(
                "{} insufficient-evidence trial(s) failed compliance",
                vb.insuff_failed
            ),
        ),
        (
            b + 5,
            b + 11,
            vb.insuff_passed,
            C_PASS,
            format!(
                "{} insufficient-evidence trial(s) passed compliance",
                vb.insuff_passed
            ),
        ),
        (
            b + 6,
            b + 10,
            vb.exc_failed,
            C_FAIL,
            format!(
                "{} unverified-exception trial(s) failed compliance",
                vb.exc_failed
            ),
        ),
        (
            b + 6,
            b + 11,
            vb.exc_passed,
            C_PASS,
            format!(
                "{} unverified-exception trial(s) passed compliance",
                vb.exc_passed
            ),
        ),
    ]);
}

pub(super) fn build_sankey_links(model: &ReportModel, has_corpus: bool) -> Vec<SankeyLink> {
    let f = &model.funnel;
    let vb = resolve_vet_buckets(f);
    let mut specs = Vec::with_capacity(if has_corpus { 15 } else { 13 });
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
    ]);
    push_vet_and_audit_links(&mut specs, b, &vb);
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

fn count_node(col: usize, val: usize, sub: &str, color: &'static str) -> SankeyNode {
    sankey_node(col, val, val.to_string(), sub, color)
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
