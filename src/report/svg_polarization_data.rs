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

//! Stage-grouped score dot projection for the inline SVG polarization strip plot.

use super::model::ReportModel;
use super::svg_charts::short_path;
use super::svg_polarization_vet::{push_vet_exhibit_section, push_vet_section};
use crate::caseload::VerdictStatus;
use std::borrow::Cow;
use std::collections::BTreeMap;

/// Pipeline stage represented by a standalone score polarization card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PolarizationStage {
    Classify,
    Docket,
    Admit,
    VetExhibits,
    Vet,
    Audit,
}

impl PolarizationStage {
    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Classify => "Classify Scores",
            Self::Docket => "Docket Scores",
            Self::Admit => "Admit Scores",
            Self::VetExhibits => "Vet Exhibit Scores",
            Self::Vet => "Vet Scores",
            Self::Audit => "Audit Scores",
        }
    }
}

pub(super) struct ScoreDot {
    pub(super) sort_key: (String, String),
    pub(super) score: f64,
    pub(super) color: &'static str,
    pub(super) opacity: &'static str,
    pub(super) radius: f64,
    pub(super) tip: String,
    pub(super) trial_anchor: Option<String>,
}

pub(super) struct PolarizationRow {
    pub(super) name: Cow<'static, str>,
    pub(super) sub: String,
    pub(super) thresh: f64,
    pub(super) left_label: &'static str,
    pub(super) right_label: &'static str,
    pub(super) dots: Vec<ScoreDot>,
}

pub(super) struct PolarizationSection {
    pub(super) stage: PolarizationStage,
    pub(super) title: &'static str,
    pub(super) description: String,
    pub(super) rows: Vec<PolarizationRow>,
    pub(super) anomalies: Vec<String>,
}

pub(super) struct RowSpec {
    pub(super) name: &'static str,
    pub(super) thresh: f64,
    pub(super) left_label: &'static str,
    pub(super) right_label: &'static str,
}

pub(super) fn collect_polarization_sections(model: &ReportModel) -> Vec<PolarizationSection> {
    let mut sections = Vec::new();
    push_classify_section(model, &mut sections);
    push_docket_section(model, &mut sections);
    push_admit_section(model, &mut sections);
    let has_vet_exhibits = push_vet_exhibit_section(model, &mut sections);
    push_vet_section(model, has_vet_exhibits, &mut sections);
    push_audit_section(model, &mut sections);
    sections
}

pub(super) fn push_section(
    sections: &mut Vec<PolarizationSection>,
    stage: PolarizationStage,
    title: &'static str,
    description: String,
    mut rows: Vec<PolarizationRow>,
) {
    if !rows.is_empty() {
        for row in &mut rows {
            row.dots.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
        }
        sections.push(PolarizationSection {
            stage,
            title,
            description,
            rows,
            anomalies: Vec::new(),
        });
    }
}

pub(super) fn push_non_empty_row(
    rows: &mut Vec<PolarizationRow>,
    spec: RowSpec,
    dots: Vec<ScoreDot>,
) {
    if !dots.is_empty() {
        rows.push(PolarizationRow {
            name: Cow::Borrowed(spec.name),
            sub: format!("n={}", dots.len()),
            thresh: spec.thresh,
            left_label: spec.left_label,
            right_label: spec.right_label,
            dots,
        });
    }
}

fn push_single_section(
    sections: &mut Vec<PolarizationSection>,
    stage: PolarizationStage,
    description: String,
    spec: RowSpec,
    dots: Vec<ScoreDot>,
) {
    let mut rows = Vec::new();
    push_non_empty_row(&mut rows, spec, dots);
    push_section(sections, stage, stage.title(), description, rows);
}

fn push_classify_section(model: &ReportModel, sections: &mut Vec<PolarizationSection>) {
    let Some(classification) = model.classification.as_ref() else {
        return;
    };
    let th = classification.threshold;
    let mut by_class: BTreeMap<&str, Vec<ScoreDot>> = BTreeMap::new();
    for (exhibit_path, class_scores) in &classification.scores {
        for (slug, &score) in class_scores {
            let matched = score >= th;
            by_class.entry(slug.as_str()).or_default().push(ScoreDot {
                sort_key: (exhibit_path.clone(), slug.clone()),
                score,
                color: if matched {
                    "var(--chart-1)"
                } else {
                    "var(--muted)"
                },
                opacity: if matched { "0.85" } else { "0.45" },
                radius: 4.0,
                tip: format!("{exhibit_path} — {slug} {score:.3}"),
                trial_anchor: None,
            });
        }
    }
    if by_class.is_empty() {
        return;
    }
    let rows: Vec<PolarizationRow> = by_class
        .into_iter()
        .map(|(slug, mut dots)| {
            dots.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
            PolarizationRow {
                name: Cow::Owned(slug.to_string()),
                sub: format!("n={}", dots.len()),
                thresh: th,
                left_label: "not matched",
                right_label: "matched",
                dots,
            }
        })
        .collect();
    sections.push(PolarizationSection {
        stage: PolarizationStage::Classify,
        title: PolarizationStage::Classify.title(),
        description: format!(
            "Per-assessed-class semantic exhibit classification (\u{2265} {th:.2} matched; < {th:.2} not matched). Shaded band marks \u{00b1}0.08 borderline scores."
        ),
        rows,
        anomalies: classification.anomalies.clone(),
    });
}

fn push_docket_section(model: &ReportModel, sections: &mut Vec<PolarizationSection>) {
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
                radius: 4.0,
                tip: format!("{} — docket {:.3}", c.short_name, s),
                trial_anchor: c.audit_summary.as_ref().map(|_| c.anchor_id.clone()),
            })
        })
        .collect();
    let dk_th = model.thresholds.docket;
    push_single_section(
        sections,
        PolarizationStage::Docket,
        format!(
            "Macro colorability screening across candidate canons (\u{2265} {dk_th:.2} opens an active case; < {dk_th:.2} is dismissed). Shaded band marks \u{00b1}0.08 borderline scores."
        ),
        RowSpec {
            name: "colorable",
            thresh: dk_th,
            left_label: "dismiss",
            right_label: "active",
        },
        docket_dots,
    );
}

fn collect_admit_chunk_dots(model: &ReportModel, ad_th: f64) -> Vec<ScoreDot> {
    model
        .canons
        .iter()
        .flat_map(|c| {
            c.exhibits.iter().flat_map(move |e| {
                let peak_idx = e.peak_chunk_index();
                e.chunks.iter().map(move |ch| {
                    let is_peak = peak_idx == Some(ch.chunk_index);
                    let chunk_admitted = ch.admissibility_score >= ad_th;
                    let line_str = match (ch.start_line, ch.end_line) {
                        (Some(s), Some(end)) => format!(" L{s}-L{end}"),
                        _ => String::new(),
                    };
                    let peak_str = if is_peak { " (peak)" } else { "" };
                    ScoreDot {
                        sort_key: (
                            c.canon_path.clone(),
                            format!("{}#{:04}", e.exhibit_path, ch.chunk_index),
                        ),
                        score: ch.admissibility_score,
                        color: if chunk_admitted {
                            "var(--chart-1)"
                        } else {
                            "var(--muted)"
                        },
                        opacity: match (chunk_admitted, is_peak) {
                            (true, true) => "0.95",
                            (true, false) => "0.75",
                            (false, true) => "0.65",
                            (false, false) => "0.40",
                        },
                        radius: if is_peak { 4.5 } else { 3.5 },
                        tip: format!(
                            "{} x {} [chunk {}/{}{line_str}] — admit {:.3}{peak_str}",
                            c.short_name,
                            short_path(&e.exhibit_path),
                            ch.chunk_index,
                            ch.total_chunks,
                            ch.admissibility_score
                        ),
                        trial_anchor: c.audit_summary.as_ref().map(|_| c.anchor_id.clone()),
                    }
                })
            })
        })
        .collect()
}

fn push_admit_section(model: &ReportModel, sections: &mut Vec<PolarizationSection>) {
    let ad_th = model.thresholds.admit;
    let admit_dots: Vec<ScoreDot> = model
        .canons
        .iter()
        .flat_map(|c| {
            c.exhibits.iter().map(move |e| {
                let tip = if e.chunks.is_empty() {
                    format!(
                        "{} x {} — admit {:.3}",
                        c.short_name,
                        short_path(&e.exhibit_path),
                        e.admissibility_score
                    )
                } else {
                    let total = e
                        .chunks
                        .first()
                        .map_or(e.chunks.len(), |ch| ch.total_chunks);
                    format!(
                        "{} x {} — admit {:.3} (max of {total} chunks)",
                        c.short_name,
                        short_path(&e.exhibit_path),
                        e.admissibility_score
                    )
                };
                ScoreDot {
                    sort_key: (c.canon_path.clone(), e.exhibit_path.clone()),
                    score: e.admissibility_score,
                    color: if e.admitted {
                        "var(--chart-1)"
                    } else {
                        "var(--muted)"
                    },
                    opacity: if e.admitted { "0.85" } else { "0.45" },
                    radius: 4.0,
                    tip,
                    trial_anchor: c.audit_summary.as_ref().map(|_| c.anchor_id.clone()),
                }
            })
        })
        .collect();

    let chunk_dots = collect_admit_chunk_dots(model, ad_th);
    if !chunk_dots.is_empty() {
        let mut rows = Vec::new();
        push_non_empty_row(
            &mut rows,
            RowSpec {
                name: "chunk",
                thresh: ad_th,
                left_label: "exclude",
                right_label: "admit",
            },
            chunk_dots,
        );
        push_non_empty_row(
            &mut rows,
            RowSpec {
                name: "exhibit",
                thresh: ad_th,
                left_label: "exclude",
                right_label: "admit",
            },
            admit_dots,
        );
        push_section(
            sections,
            PolarizationStage::Admit,
            PolarizationStage::Admit.title(),
            format!(
                "Per-chunk and max-pooled per-exhibit admissibility for docketed canons (\u{2265} {ad_th:.2} admits the file or metadata plane as evidence; < {ad_th:.2} excludes it)."
            ),
            rows,
        );
    } else {
        push_single_section(
            sections,
            PolarizationStage::Admit,
            format!(
                "Per-exhibit admissibility for docketed canons (\u{2265} {ad_th:.2} admits the file or metadata plane as evidence; < {ad_th:.2} excludes it)."
            ),
            RowSpec {
                name: "admissible",
                thresh: ad_th,
                left_label: "exclude",
                right_label: "admit",
            },
            admit_dots,
        );
    }
}

fn push_audit_section(model: &ReportModel, sections: &mut Vec<PolarizationSection>) {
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
                radius: 6.0,
                tip: format!("{} — audit {:.2}", c.short_name, s),
                trial_anchor: Some(c.anchor_id.clone()),
            })
        })
        .collect();
    let au_th = model.thresholds.audit;
    push_single_section(
        sections,
        PolarizationStage::Audit,
        format!(
            "Substantive generative compliance adjudication on contested cases (\u{2265} {au_th:.2} pass; < {au_th:.2} fail)."
        ),
        RowSpec {
            name: "verdict",
            thresh: au_th,
            left_label: "fail",
            right_label: "pass",
        },
        audit_dots,
    );
}
