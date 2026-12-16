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

use super::model::{CanonLifecycle, ReportModel, VetClearance};
use super::svg_charts::short_path;
use crate::caseload::VerdictStatus;
use std::fmt::Write as _;

/// Pipeline stage represented by a standalone score polarization card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PolarizationStage {
    Docket,
    Admit,
    Vet,
    Audit,
}

impl PolarizationStage {
    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Docket => "Docket Scores",
            Self::Admit => "Admit Scores",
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
    pub(super) name: &'static str,
    pub(super) sub: String,
    pub(super) thresh: f64,
    pub(super) left_label: &'static str,
    pub(super) right_label: &'static str,
    pub(super) dots: Vec<ScoreDot>,
}

pub(super) struct PolarizationSection {
    pub(super) stage: PolarizationStage,
    pub(super) description: String,
    pub(super) rows: Vec<PolarizationRow>,
}

struct RowSpec {
    name: &'static str,
    thresh: f64,
    left_label: &'static str,
    right_label: &'static str,
}

struct VetGateDotInput<'a> {
    canon_path: &'a str,
    score: f64,
    active: bool,
    active_color: &'static str,
    tip: String,
    trial_anchor: Option<String>,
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

    /// Returns `false` when an earlier gate (`absent` or `exc sat`) already cleared the case,
    /// so its dot on the `compliant` row renders as muted `Neutral` gray instead of green on the left.
    const fn decided_by_compliant_gate(self) -> bool {
        !matches!(
            self,
            Self::Pass(VetClearance::ConstructAbsent | VetClearance::VerifiedException)
        )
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

pub(super) fn collect_polarization_sections(model: &ReportModel) -> Vec<PolarizationSection> {
    let mut sections = Vec::new();
    push_docket_admit_sections(model, &mut sections);
    push_vet_section(model, &mut sections);
    push_audit_section(model, &mut sections);
    sections
}

fn push_section(
    sections: &mut Vec<PolarizationSection>,
    stage: PolarizationStage,
    description: String,
    mut rows: Vec<PolarizationRow>,
) {
    if !rows.is_empty() {
        for row in &mut rows {
            row.dots.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
        }
        sections.push(PolarizationSection {
            stage,
            description,
            rows,
        });
    }
}

fn push_non_empty_row(rows: &mut Vec<PolarizationRow>, spec: RowSpec, dots: Vec<ScoreDot>) {
    if !dots.is_empty() {
        rows.push(PolarizationRow {
            name: spec.name,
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
    push_section(sections, stage, description, rows);
}

fn push_docket_admit_sections(model: &ReportModel, sections: &mut Vec<PolarizationSection>) {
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
                radius: 4.0,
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
    let ad_th = model.thresholds.admit;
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

fn vet_gate_dot(input: VetGateDotInput<'_>) -> ScoreDot {
    ScoreDot {
        sort_key: (input.canon_path.to_string(), String::new()),
        score: input.score,
        color: if input.active {
            input.active_color
        } else {
            "var(--muted)"
        },
        opacity: if input.active { "0.9" } else { "0.45" },
        radius: 5.0,
        tip: input.tip,
        trial_anchor: input.trial_anchor,
    }
}

fn vet_section_description(model: &ReportModel, rows: &[PolarizationRow]) -> String {
    let th = &model.thresholds;
    let has_present = rows.iter().any(|r| r.name == "present");
    let has_exc = rows.iter().any(|r| r.name == "exception");
    let has_exc_sat = rows.iter().any(|r| r.name == "exc sat");
    if has_present || has_exc_sat {
        format!(
            "Fast discriminative clearance before generative audit: clears cases when the governed construct is absent (present < {:.2}), a declared exception is satisfied (exc sat \u{2265} {:.2}), or direct compliance is high without an exception claim (compliant \u{2265} {:.2} and exception < {:.2}).",
            th.vet_construct_present, th.vet_exception_satisfied, th.vet, th.vet_exception
        )
    } else if has_exc {
        format!(
            "Fast discriminative clearance before generative audit: clears cases when direct compliance is high (\u{2265} {:.2}) without an exception claim (< {:.2}).",
            th.vet, th.vet_exception
        )
    } else {
        format!(
            "Fast discriminative clearance before generative audit: clears cases when direct compliance reaches \u{2265} {:.2}.",
            th.vet
        )
    }
}

fn push_vet_section(model: &ReportModel, sections: &mut Vec<PolarizationSection>) {
    let (mut direct_dots, mut exc_dots, mut present_dots, mut exc_sat_dots) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let th = &model.thresholds;
    for c in &model.canons {
        let Some(direct) = c.vet_score else {
            continue;
        };
        let outcome = classify_vet_outcome(c, model);
        let tip = format_vet_tip(c, direct, outcome);
        let anchor = c.audit_summary.as_ref().map(|_| c.anchor_id.clone());
        direct_dots.push(vet_gate_dot(VetGateDotInput {
            canon_path: &c.canon_path,
            score: direct,
            active: outcome.decided_by_compliant_gate(),
            active_color: outcome.color(),
            tip: tip.clone(),
            trial_anchor: anchor.clone(),
        }));
        if let Some(exc) = c.vet_exception_score {
            exc_dots.push(vet_gate_dot(VetGateDotInput {
                canon_path: &c.canon_path,
                score: exc,
                active: exc >= th.vet_exception,
                active_color: "var(--warning)",
                tip: tip.clone(),
                trial_anchor: anchor.clone(),
            }));
        }
        if let Some(present) = c.vet_construct_present_score {
            present_dots.push(vet_gate_dot(VetGateDotInput {
                canon_path: &c.canon_path,
                score: present,
                active: present < th.vet_construct_present,
                active_color: "var(--success)",
                tip: tip.clone(),
                trial_anchor: anchor.clone(),
            }));
        }
        if let Some(exc_sat) = c.vet_exception_satisfied_score {
            exc_sat_dots.push(vet_gate_dot(VetGateDotInput {
                canon_path: &c.canon_path,
                score: exc_sat,
                active: exc_sat >= th.vet_exception_satisfied,
                active_color: "var(--success)",
                tip,
                trial_anchor: anchor,
            }));
        }
    }
    let mut vet_rows = Vec::new();
    push_non_empty_row(
        &mut vet_rows,
        RowSpec {
            name: "present",
            thresh: th.vet_construct_present,
            left_label: "absent",
            right_label: "present",
        },
        present_dots,
    );
    push_non_empty_row(
        &mut vet_rows,
        RowSpec {
            name: "exception",
            thresh: th.vet_exception,
            left_label: "none",
            right_label: "exception",
        },
        exc_dots,
    );
    push_non_empty_row(
        &mut vet_rows,
        RowSpec {
            name: "exc sat",
            thresh: th.vet_exception_satisfied,
            left_label: "unsatisfied",
            right_label: "satisfied",
        },
        exc_sat_dots,
    );
    push_non_empty_row(
        &mut vet_rows,
        RowSpec {
            name: "compliant",
            thresh: th.vet,
            left_label: "contested",
            right_label: "compliant",
        },
        direct_dots,
    );
    let vet_desc = vet_section_description(model, &vet_rows);
    push_section(sections, PolarizationStage::Vet, vet_desc, vet_rows);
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
