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

//! Vet case-level and exhibit-level score dot projection for the inline SVG polarization strip plot.

use super::model::{CanonLifecycle, ExhibitEntry, ReportModel, VetClearance, VetContestation};
use super::svg_charts::short_path;
use super::svg_polarization_data::{
    PolarizationRow, PolarizationSection, PolarizationStage, RowSpec, ScoreDot, push_non_empty_row,
    push_section,
};
use crate::caseload::ExhibitVettingScores;
use std::fmt::Write as _;

#[derive(Default)]
struct VetGateBuckets {
    present: Vec<ScoreDot>,
    diff_triggered: Vec<ScoreDot>,
    evidence_sufficient: Vec<ScoreDot>,
    exception: Vec<ScoreDot>,
    exc_sat: Vec<ScoreDot>,
    direct: Vec<ScoreDot>,
}

struct VetUnitInput<'a> {
    canon_path: &'a str,
    exhibit_path: &'a str,
    radius: f64,
    direct: f64,
    exception: Option<f64>,
    present: Option<f64>,
    exc_sat: Option<f64>,
    diff_triggered: Option<f64>,
    evidence_sufficient: Option<f64>,
    outcome: VetJointOutcome,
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

    const fn decided_by_compliant_gate(self) -> bool {
        !matches!(
            self,
            Self::Pass(
                VetClearance::ConstructAbsent
                    | VetClearance::VerifiedException
                    | VetClearance::DiffUnaffected
            )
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

fn classify_exhibit_vet_outcome(exhibit: &ExhibitEntry, model: &ReportModel) -> VetJointOutcome {
    if let Some(clearance) = exhibit.vet_clearance(&model.thresholds) {
        return VetJointOutcome::Pass(clearance);
    }
    if exhibit.vet_contestation(&model.thresholds) == Some(VetContestation::UnverifiedException) {
        return VetJointOutcome::Exception;
    }
    VetJointOutcome::Active
}

fn format_vet_tip(canon: &CanonLifecycle, direct: f64, outcome: VetJointOutcome) -> String {
    let has_aux = canon.vet_exception_score.is_some()
        || canon.vet_construct_present_score.is_some()
        || canon.vet_exception_satisfied_score.is_some()
        || canon.vet_diff_triggered_score.is_some()
        || canon.vet_evidence_sufficient_score.is_some()
        || canon.vet_revet_outcome.is_some();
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
    if let Some(dt) = canon.vet_diff_triggered_score {
        let _ = write!(tip, " · diff {dt:.3}");
    }
    if let Some(ev) = canon.vet_evidence_sufficient_score {
        let _ = write!(tip, " · evidence {ev:.3}");
    }
    if let Some(revet) = canon.vet_revet_outcome {
        let _ = write!(tip, " · re-vet {}", revet.as_str());
    }
    let _ = write!(tip, " ({})", outcome.label());
    tip
}

fn format_vet_exhibit_tip(
    canon: &CanonLifecycle,
    exhibit_path: &str,
    scores: &ExhibitVettingScores,
    outcome: VetJointOutcome,
) -> String {
    let mut tip = format!(
        "{} x {} — vet {:.3}",
        canon.short_name,
        short_path(exhibit_path),
        scores.vetting_score
    );
    if let Some(exc) = scores.exception_claim_score {
        let _ = write!(tip, " · exc {exc:.3}");
    }
    if let Some(present) = scores.construct_present_score {
        let _ = write!(tip, " · present {present:.3}");
    }
    if let Some(exc_sat) = scores.exception_satisfied_score {
        let _ = write!(tip, " · exc_sat {exc_sat:.3}");
    }
    if let Some(dt) = scores.diff_triggered_score {
        let _ = write!(tip, " · diff {dt:.3}");
    }
    let _ = write!(tip, " ({})", outcome.label());
    tip
}

impl VetUnitInput<'_> {
    fn dot(&self, score: f64, active: bool, active_color: &'static str) -> ScoreDot {
        ScoreDot {
            sort_key: (self.canon_path.to_string(), self.exhibit_path.to_string()),
            score,
            color: if active { active_color } else { "var(--muted)" },
            opacity: if active { "0.9" } else { "0.45" },
            radius: self.radius,
            tip: self.tip.clone(),
            trial_anchor: self.trial_anchor.clone(),
        }
    }
}

fn push_vet_unit_dots(model: &ReportModel, unit: VetUnitInput<'_>, buckets: &mut VetGateBuckets) {
    let th = &model.thresholds;
    buckets.direct.push(unit.dot(
        unit.direct,
        unit.outcome.decided_by_compliant_gate(),
        unit.outcome.color(),
    ));
    if let Some(exc) = unit.exception {
        buckets
            .exception
            .push(unit.dot(exc, exc >= th.vet_exception, "var(--warning)"));
    }
    if let Some(present) = unit.present {
        buckets.present.push(unit.dot(
            present,
            present < th.vet_construct_present,
            "var(--success)",
        ));
    }
    if let Some(exc_sat) = unit.exc_sat {
        buckets.exc_sat.push(unit.dot(
            exc_sat,
            exc_sat >= th.vet_exception_satisfied,
            "var(--success)",
        ));
    }
    if let Some(diff_trig) = unit.diff_triggered {
        buckets.diff_triggered.push(unit.dot(
            diff_trig,
            diff_trig < th.vet_diff_triggered,
            "var(--success)",
        ));
    }
    if let Some(ev_suff) = unit.evidence_sufficient {
        buckets.evidence_sufficient.push(unit.dot(
            ev_suff,
            ev_suff < th.vet_evidence_sufficient,
            "var(--warning)",
        ));
    }
}

fn build_vet_rows(model: &ReportModel, buckets: VetGateBuckets) -> Vec<PolarizationRow> {
    let th = &model.thresholds;
    let mut rows = Vec::new();
    push_non_empty_row(
        &mut rows,
        RowSpec {
            name: "present",
            thresh: th.vet_construct_present,
            left_label: "absent",
            right_label: "present",
        },
        buckets.present,
    );
    push_non_empty_row(
        &mut rows,
        RowSpec {
            name: "diff",
            thresh: th.vet_diff_triggered,
            left_label: "unaffected",
            right_label: "triggered",
        },
        buckets.diff_triggered,
    );
    push_non_empty_row(
        &mut rows,
        RowSpec {
            name: "evidence",
            thresh: th.vet_evidence_sufficient,
            left_label: "re-vet",
            right_label: "sufficient",
        },
        buckets.evidence_sufficient,
    );
    push_non_empty_row(
        &mut rows,
        RowSpec {
            name: "exception",
            thresh: th.vet_exception,
            left_label: "none",
            right_label: "exception",
        },
        buckets.exception,
    );
    push_non_empty_row(
        &mut rows,
        RowSpec {
            name: "exc sat",
            thresh: th.vet_exception_satisfied,
            left_label: "unsatisfied",
            right_label: "satisfied",
        },
        buckets.exc_sat,
    );
    push_non_empty_row(
        &mut rows,
        RowSpec {
            name: "compliant",
            thresh: th.vet,
            left_label: "contested",
            right_label: "compliant",
        },
        buckets.direct,
    );
    rows
}

pub(super) fn push_vet_exhibit_section(
    model: &ReportModel,
    sections: &mut Vec<PolarizationSection>,
) -> bool {
    let has_multi_exhibit_case = model
        .canons
        .iter()
        .any(|c| c.exhibits.iter().filter(|e| e.vet_scores.is_some()).count() > 1);
    if !has_multi_exhibit_case {
        return false;
    }

    let mut buckets = VetGateBuckets::default();
    for c in &model.canons {
        let anchor = c.audit_summary.as_ref().map(|_| c.anchor_id.clone());
        for ex in &c.exhibits {
            let Some(scores) = ex.vet_scores.as_ref() else {
                continue;
            };
            let outcome = classify_exhibit_vet_outcome(ex, model);
            let tip = format_vet_exhibit_tip(c, &ex.exhibit_path, scores, outcome);
            push_vet_unit_dots(
                model,
                VetUnitInput {
                    canon_path: &c.canon_path,
                    exhibit_path: &ex.exhibit_path,
                    radius: 4.0,
                    direct: scores.vetting_score,
                    exception: scores.exception_claim_score,
                    present: scores.construct_present_score,
                    exc_sat: scores.exception_satisfied_score,
                    diff_triggered: scores.diff_triggered_score,
                    evidence_sufficient: None,
                    outcome,
                    tip,
                    trial_anchor: anchor.clone(),
                },
                &mut buckets,
            );
        }
    }

    let rows = build_vet_rows(model, buckets);
    if rows.is_empty() {
        return false;
    }
    let th = &model.thresholds;
    let desc = format!(
        "Per-exhibit discriminative vetting across admitted file exhibits (canon \u{00d7} file): clears individual files when the governed construct is absent (present < {:.2}), a declared exception is satisfied (exc sat \u{2265} {:.2}), or direct compliance is high without an exception claim (compliant \u{2265} {:.2} and exception < {:.2}), pruning clean files before case-level rollup.",
        th.vet_construct_present, th.vet_exception_satisfied, th.vet, th.vet_exception
    );
    push_section(
        sections,
        PolarizationStage::VetExhibits,
        PolarizationStage::VetExhibits.title(),
        desc,
        rows,
    );
    true
}

fn vet_section_description(
    model: &ReportModel,
    rows: &[PolarizationRow],
    has_vet_exhibits: bool,
) -> String {
    let th = &model.thresholds;
    let has_present = rows.iter().any(|r| r.name == "present");
    let has_exc = rows.iter().any(|r| r.name == "exception");
    let has_exc_sat = rows.iter().any(|r| r.name == "exc sat");
    let prefix = if has_vet_exhibits {
        "Conservative case-level rollup across each canon's admitted exhibits"
    } else {
        "Fast discriminative clearance before generative audit"
    };
    if has_present || has_exc_sat {
        format!(
            "{prefix}: clears cases when the governed construct is absent (present < {:.2}), a declared exception is satisfied (exc sat \u{2265} {:.2}), or direct compliance is high without an exception claim (compliant \u{2265} {:.2} and exception < {:.2}).",
            th.vet_construct_present, th.vet_exception_satisfied, th.vet, th.vet_exception
        )
    } else if has_exc {
        format!(
            "{prefix}: clears cases when direct compliance is high (\u{2265} {:.2}) without an exception claim (< {:.2}).",
            th.vet, th.vet_exception
        )
    } else {
        format!(
            "{prefix}: clears cases when direct compliance reaches \u{2265} {:.2}.",
            th.vet
        )
    }
}

pub(super) fn push_vet_section(
    model: &ReportModel,
    has_vet_exhibits: bool,
    sections: &mut Vec<PolarizationSection>,
) {
    let mut buckets = VetGateBuckets::default();
    for c in &model.canons {
        let Some(direct) = c.vet_score else {
            continue;
        };
        let outcome = classify_vet_outcome(c, model);
        let tip = format_vet_tip(c, direct, outcome);
        let anchor = c.audit_summary.as_ref().map(|_| c.anchor_id.clone());
        push_vet_unit_dots(
            model,
            VetUnitInput {
                canon_path: &c.canon_path,
                exhibit_path: "",
                radius: 5.0,
                direct,
                exception: c.vet_exception_score,
                present: c.vet_construct_present_score,
                exc_sat: c.vet_exception_satisfied_score,
                diff_triggered: c.vet_diff_triggered_score,
                evidence_sufficient: c.vet_evidence_sufficient_score,
                outcome,
                tip,
                trial_anchor: anchor,
            },
            &mut buckets,
        );
    }
    let rows = build_vet_rows(model, buckets);
    let desc = vet_section_description(model, &rows, has_vet_exhibits);
    let title = if has_vet_exhibits {
        "Vet Case Scores"
    } else {
        PolarizationStage::Vet.title()
    };
    push_section(sections, PolarizationStage::Vet, title, desc, rows);
}
