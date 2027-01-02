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

//! Pure deterministic `Caseload` + `TelemetryEvent` projection into [`ReportModel`].

use super::model::{
    CanonFate, CanonLifecycle, ExecutedStages, ExhibitEntry, FunnelCounts, ReportModel,
    StageThresholds, VetClearance, VetContestation,
};
use super::telemetry_join::summarize_telemetry;
use crate::caseload::{
    AdmissibilityStatus, CanonAdjudication, Caseload, ColorabilityStatus, TrialDisposition,
    VerdictStatus, VettingStatus,
};
use crate::telemetry::TelemetryEvent;
use std::collections::{BTreeMap, BTreeSet};

/// Projects a borrowed `Caseload` and optional `TelemetryEvent` log into a deterministic [`ReportModel`].
///
/// When `telemetry` is `None`, the returned model omits stage timings, token totals, and per-canon
/// call latencies (`model.telemetry` is `None`).
pub fn build_report_model(
    caseload: &Caseload,
    telemetry: Option<&[TelemetryEvent]>,
) -> ReportModel {
    let pr_title = caseload.intake.as_ref().and_then(|i| i.pr_title.clone());
    let mut diff_patches = BTreeMap::new();
    let mut modified_files = 0usize;
    if let Some(intake) = &caseload.intake {
        modified_files = intake.diffs.len();
        for (path, art) in &intake.diffs {
            if let Some(patch) = &art.patch {
                diff_patches.insert(path.clone(), patch.clone());
            }
        }
    }

    let (telemetry_summary, audit_calls) = telemetry
        .map(summarize_telemetry)
        .unwrap_or_else(|| (None, BTreeMap::new()));

    let adjudications: BTreeMap<&str, &CanonAdjudication> = caseload
        .verdict
        .as_ref()
        .map(|v| {
            v.adjudications
                .iter()
                .map(|a| (a.canon_path.as_str(), a))
                .collect()
        })
        .unwrap_or_default();

    let candidate_ids = collect_canon_ids(caseload);
    let classify_survivors: Option<BTreeSet<&str>> = caseload
        .classification
        .as_ref()
        .and_then(|c| c.candidate_canons.as_ref())
        .map(|list| list.iter().map(String::as_str).collect());
    let mut exhibit_set = BTreeSet::new();
    if let Some(disc) = &caseload.discovery {
        for f in &disc.target_files {
            exhibit_set.insert(f.clone());
        }
    }

    let mut canons = Vec::with_capacity(candidate_ids.len());
    let corpus_count = caseload
        .discovery
        .as_ref()
        .and_then(|d| d.corpus_count)
        .map(|c| c.max(candidate_ids.len()));
    let untriggered = corpus_count.map(|c| c.saturating_sub(candidate_ids.len()));
    let mut funnel = FunnelCounts {
        corpus_count,
        untriggered,
        candidates: candidate_ids.len(),
        classify_forwarded: classify_survivors.as_ref().map(|_| 0),
        classify_pruned: classify_survivors.as_ref().map(|_| 0),
        ..FunnelCounts::default()
    };

    let thresholds = StageThresholds::from_caseload(caseload);

    for id in candidate_ids {
        let classify_pruned = classify_survivors
            .as_ref()
            .is_some_and(|survivors| !survivors.contains(id.as_str()));
        let lc = project_canon(
            &id,
            caseload,
            classify_pruned,
            &adjudications,
            &audit_calls,
            &mut exhibit_set,
        );
        accumulate_funnel(&lc, &thresholds, &mut funnel);
        canons.push(lc);
    }

    canons.sort_by(|a, b| {
        a.fate
            .cmp(&b.fate)
            .then_with(|| {
                b.docket_score
                    .unwrap_or(-1.0)
                    .total_cmp(&a.docket_score.unwrap_or(-1.0))
            })
            .then_with(|| a.canon_path.cmp(&b.canon_path))
    });

    ReportModel {
        pr_title,
        verdict_status: caseload.verdict.as_ref().map(|v| v.status),
        verdict_summary: caseload.verdict.as_ref().map(|v| v.summary.clone()),
        exhibit_columns: exhibit_set.into_iter().collect(),
        diff_patches,
        modified_files,
        thresholds,
        executed_stages: ExecutedStages::from_caseload(caseload),
        funnel,
        canons,
        classification: caseload.classification.clone(),
        telemetry: telemetry_summary,
    }
}

fn collect_canon_ids(caseload: &Caseload) -> Vec<String> {
    let mut ids = BTreeSet::new();
    if let Some(disc) = &caseload.discovery {
        ids.extend(disc.candidate_canons.iter().cloned());
    }
    if let Some(cls) = &caseload.classification
        && let Some(cands) = &cls.candidate_canons
    {
        ids.extend(cands.iter().cloned());
    }
    if let Some(dock) = &caseload.docket {
        ids.extend(dock.cases.keys().cloned());
    }
    if let Some(verd) = &caseload.verdict {
        ids.extend(verd.adjudications.iter().map(|a| a.canon_path.clone()));
    }
    ids.into_iter().collect()
}

fn project_canon(
    id: &str,
    caseload: &Caseload,
    classify_pruned: bool,
    adjudications: &BTreeMap<&str, &CanonAdjudication>,
    audit_calls: &BTreeMap<String, (u64, u64)>,
    exhibit_set: &mut BTreeSet<String>,
) -> CanonLifecycle {
    let dk = caseload.docket.as_ref().and_then(|d| d.cases.get(id));
    let docket_score = dk.map(|x| x.colorability_score);
    let docketed = dk.is_some_and(|x| x.colorability_status == ColorabilityStatus::Docketed);

    let vt = caseload.vetting.as_ref().and_then(|v| v.cases.get(id));
    let exhibits: Vec<ExhibitEntry> = caseload
        .evidence
        .as_ref()
        .and_then(|ev| ev.exhibits.get(id))
        .map(|list| {
            list.iter()
                .map(|e| {
                    exhibit_set.insert(e.file_path.clone());
                    let admitted = e.admissibility_status == AdmissibilityStatus::Admitted;
                    let vet_scores = admitted
                        .then(|| vt.and_then(|v| v.exhibit_scores.get(&e.file_path).cloned()))
                        .flatten();
                    let vet_contested = vet_scores.as_ref().map(|_| {
                        vt.is_some_and(|v| {
                            if v.vetting_status == VettingStatus::Vetted {
                                false
                            } else if !v.contested_exhibits.is_empty() {
                                v.contested_exhibits.iter().any(|p| p == &e.file_path)
                                    || v.contested_spans.iter().any(|s| s.path == e.file_path)
                            } else {
                                true
                            }
                        })
                    });
                    ExhibitEntry {
                        exhibit_path: e.file_path.clone(),
                        admissibility_score: e.admissibility_score,
                        admitted,
                        chunks: e.chunks.clone(),
                        vet_scores,
                        vet_contested,
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    let dm = caseload.dismissal.as_ref().and_then(|d| d.cases.get(id));
    let vet_score = vt.map(|x| x.vetting_score);
    let vet_exception_score = dm.and_then(|x| x.exception_claim_score);
    let vet_construct_present_score = dm.and_then(|x| x.construct_present_score);
    let vet_exception_satisfied_score = dm.and_then(|x| x.exception_satisfied_score);
    let vet_diff_triggered_score = dm.and_then(|x| x.diff_triggered_score);
    let vet_evidence_sufficient_score = vt.and_then(|x| x.evidence_sufficient_score);
    let vet_revet_outcome = vt.and_then(|x| x.revet_outcome);
    let vetted = vt.map(|x| x.vetting_status == VettingStatus::Vetted);

    let adj = adjudications.get(id).copied();
    let is_contested_audit = adj.is_some() && (vetted == Some(false) || caseload.vetting.is_none());
    let (audit_score, audit_status, audit_summary, audit_remediation) =
        project_audit_fields(adj, is_contested_audit);
    let annotations = adj.map(|a| a.annotations.clone()).unwrap_or_default();

    let fate = derive_fate(
        caseload,
        classify_pruned,
        docketed,
        &exhibits,
        vetted,
        audit_status,
    );
    let (audit_latency_ms, audit_total_tokens) = audit_calls
        .get(id)
        .map(|&(ms, tok)| (Some(ms), Some(tok)))
        .unwrap_or((None, None));

    let trial_case = caseload.trial.as_ref().and_then(|t| t.cases.get(id));
    let trial_disposition = trial_case.map(|t| t.disposition);
    let trial_compliant_score = trial_case.and_then(|t| t.compliant_score);
    let trial_violates_score = trial_case.and_then(|t| t.violates_score);
    let trial_anchor_count = trial_case.map_or(0, |t| t.anchors.len());

    CanonLifecycle {
        canon_path: id.to_string(),
        short_name: short_canon_name(id),
        pack: canon_pack_name(id),
        anchor_id: slugify_anchor(id),
        fate,
        docket_score,
        docketed,
        exhibits,
        vet_score,
        vet_exception_score,
        vet_construct_present_score,
        vet_exception_satisfied_score,
        vet_diff_triggered_score,
        vet_evidence_sufficient_score,
        vet_revet_outcome,
        vetted,
        trial_disposition,
        trial_compliant_score,
        trial_violates_score,
        trial_anchor_count,
        audit_score,
        audit_status,
        audit_summary,
        audit_remediation,
        annotations,
        audit_latency_ms,
        audit_total_tokens,
    }
}

fn project_audit_fields(
    adj: Option<&CanonAdjudication>,
    is_contested_audit: bool,
) -> (
    Option<f64>,
    Option<VerdictStatus>,
    Option<String>,
    Option<String>,
) {
    if !is_contested_audit {
        return (None, None, None, None);
    }
    let Some(a) = adj else {
        return (None, None, None, None);
    };
    let remediation = (a.status == VerdictStatus::Fail)
        .then(|| {
            a.remediation
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .flatten()
        .map(ToString::to_string);
    (
        Some(a.compliance_score),
        Some(a.status),
        Some(a.compliance_summary.clone()),
        remediation,
    )
}

fn derive_fate(
    caseload: &Caseload,
    classify_pruned: bool,
    docketed: bool,
    exhibits: &[ExhibitEntry],
    vetted: Option<bool>,
    audit_status: Option<VerdictStatus>,
) -> CanonFate {
    if let Some(status) = audit_status {
        return match status {
            VerdictStatus::Fail => CanonFate::Fail,
            VerdictStatus::Pass => CanonFate::AuditPass,
        };
    }
    if vetted == Some(true) {
        return CanonFate::Vetted;
    }
    if vetted == Some(false) {
        return CanonFate::Pending;
    }
    if caseload.evidence.is_some() && docketed && !exhibits.iter().any(|e| e.admitted) {
        return CanonFate::AdmitExcluded;
    }
    if classify_pruned && !docketed {
        return CanonFate::ClassifyPruned;
    }
    if caseload.docket.is_some() && !docketed {
        return CanonFate::DocketDismissed;
    }
    CanonFate::Pending
}

fn accumulate_funnel(lc: &CanonLifecycle, thresholds: &StageThresholds, funnel: &mut FunnelCounts) {
    if let (Some(fwd), Some(pruned)) = (
        funnel.classify_forwarded.as_mut(),
        funnel.classify_pruned.as_mut(),
    ) {
        if lc.fate == CanonFate::ClassifyPruned {
            *pruned += 1;
        } else {
            *fwd += 1;
        }
    }
    if lc.docketed {
        funnel.docketed += 1;
    } else if lc.docket_score.is_some() {
        funnel.dismissed += 1;
    }
    let admitted_n = lc.exhibits.iter().filter(|e| e.admitted).count();
    let excluded_n = lc.exhibits.len().saturating_sub(admitted_n);
    funnel.admitted_exhibits += admitted_n;
    funnel.excluded_exhibits += excluded_n;
    if !lc.exhibits.is_empty() {
        if admitted_n > 0 {
            funnel.admitted_cases += 1;
        } else {
            funnel.excluded_cases += 1;
        }
    }
    match lc.vetted {
        Some(true) => {
            funnel.vetted += 1;
            match lc
                .vet_clearance(thresholds)
                .unwrap_or(VetClearance::DirectCompliance)
            {
                VetClearance::ConstructAbsent | VetClearance::DiffUnaffected => {
                    funnel.vet_de_facto_compliant += 1;
                }
                VetClearance::VerifiedException => funnel.vet_exception_satisfied += 1,
                VetClearance::DirectCompliance | VetClearance::Mixed => {
                    funnel.vet_prima_facie_compliant += 1;
                }
            }
        }
        Some(false) => {
            funnel.contested += 1;
            match lc
                .vet_contestation(thresholds)
                .unwrap_or(VetContestation::InsufficientEvidence)
            {
                VetContestation::UnverifiedException => {
                    funnel.vet_unverified_exception += 1;
                    match lc.audit_status {
                        Some(VerdictStatus::Pass) => funnel.audit_exception_passed += 1,
                        Some(VerdictStatus::Fail) => funnel.audit_exception_failed += 1,
                        None => {}
                    }
                }
                VetContestation::InsufficientEvidence => {
                    funnel.vet_insufficient_evidence += 1;
                    match lc.audit_status {
                        Some(VerdictStatus::Pass) => funnel.audit_insufficient_passed += 1,
                        Some(VerdictStatus::Fail) => funnel.audit_insufficient_failed += 1,
                        None => {}
                    }
                }
            }
        }
        None => {}
    }
    match lc.trial_disposition {
        Some(TrialDisposition::Cleared) => funnel.trial_cleared += 1,
        Some(TrialDisposition::Failed) => funnel.trial_failed += 1,
        Some(TrialDisposition::Escalated) => funnel.trial_escalated += 1,
        None => {}
    }
    match lc.audit_status {
        Some(VerdictStatus::Pass) => funnel.audit_passed += 1,
        Some(VerdictStatus::Fail) => funnel.audit_failed += 1,
        None => {}
    }
}

fn short_canon_name(id: &str) -> String {
    id.rsplit('/')
        .next()
        .unwrap_or(id)
        .trim_end_matches(".canon.md")
        .to_string()
}

fn canon_pack_name(id: &str) -> String {
    id.strip_prefix("standard:")
        .unwrap_or(id)
        .split('/')
        .next()
        .unwrap_or("workspace")
        .to_string()
}

fn slugify_anchor(id: &str) -> String {
    id.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}
