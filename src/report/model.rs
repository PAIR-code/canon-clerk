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

//! Pure deterministic view-model projection over `Caseload` and optional `TelemetryEvent` logs.

use super::telemetry_join::{TelemetrySummary, summarize_telemetry};
use crate::admit::DEFAULT_ADMIT_THRESHOLD;
use crate::audit::DEFAULT_AUDIT_THRESHOLD;
use crate::caseload::{
    AdmissibilityStatus, CanonAdjudication, Caseload, CodeAnnotation, ColorabilityStatus,
    VerdictStatus, VettingStatus,
};
use crate::docket::DEFAULT_DOCKET_THRESHOLD;
use crate::telemetry::TelemetryEvent;
use crate::vet::{DEFAULT_VET_EXCEPTION_THRESHOLD, DEFAULT_VET_THRESHOLD};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Output format supported by `canon-clerk report`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReportFormat {
    /// Self-contained single-file HTML report with inline SVG charts.
    #[default]
    Html,
    /// GitHub Flavored Markdown with Mermaid diagrams and `<details>` accordions.
    Markdown,
}

/// Terminal lifecycle fate of a candidate canon within the projected `Caseload`.
#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum CanonFate {
    /// Failed substantive compliance adjudication in `audit`.
    Fail,
    /// Contested in `vet` and passed substantive adjudication in `audit`.
    AuditPass,
    /// Cleared on the papers in `vet` without invoking `audit`.
    Vetted,
    /// Docketed, but zero exhibits survived `admit`.
    AdmitExcluded,
    /// Dismissed during macro `docket` screening.
    DocketDismissed,
    /// Partial caseload where downstream stages have not executed yet.
    Pending,
}

impl CanonFate {
    /// Returns a stable machine-readable attribute string for filtering.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fail => "fail",
            Self::AuditPass => "audit_pass",
            Self::Vetted => "vetted",
            Self::AdmitExcluded => "admit_excluded",
            Self::DocketDismissed => "docket_dismissed",
            Self::Pending => "pending",
        }
    }
}

/// Per-exhibit admissibility record projected for a single canon.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct ExhibitEntry {
    /// Exhibit file path or filing metadata plane identifier (e.g., `pr_title`).
    pub exhibit_path: String,
    /// Continuous admissibility score in `[0.0, 1.0]`.
    pub admissibility_score: f64,
    /// Admitted vs. excluded status.
    pub admitted: bool,
}

/// Unified lifecycle view of one candidate canon across executed stages.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct CanonLifecycle {
    /// Full canonical identifier (`canon_path`).
    pub canon_path: String,
    /// Short display slug (filename without `.canon.md`).
    pub short_name: String,
    /// Pack or realm prefix (e.g. `canon-authoring`, `.canons`).
    pub pack: String,
    /// Slug safe for HTML element IDs.
    pub anchor_id: String,
    /// Terminal fate within the available `Caseload` stages.
    pub fate: CanonFate,
    /// Macro `docket` colorability score, if `docket` executed.
    pub docket_score: Option<f64>,
    /// Whether `docket` opened this canon as an active case.
    pub docketed: bool,
    /// Per-exhibit `admit` assessments, if `admit` executed.
    pub exhibits: Vec<ExhibitEntry>,
    /// Prima facie `vet` compliance score, if `vet` executed.
    pub vet_score: Option<f64>,
    /// Optional discriminative exception-claim score from `vet`.
    pub vet_exception_score: Option<f64>,
    /// Whether `vet` cleared (`true`) or contested (`false`) this case.
    pub vetted: Option<bool>,
    /// Substantive `audit` compliance score, if adjudicated in `audit`.
    pub audit_score: Option<f64>,
    /// Substantive `audit` pass/fail status, if adjudicated in `audit`.
    pub audit_status: Option<VerdictStatus>,
    /// Substantive `audit` compliance summary prose.
    pub audit_summary: Option<String>,
    /// Structured source-line annotations from `audit`.
    pub annotations: Vec<CodeAnnotation>,
    /// Per-canon `audit` call latency in milliseconds from `--telemetry`, if joined.
    pub audit_latency_ms: Option<u64>,
    /// Per-canon `audit` total token count from `--telemetry`, if joined.
    pub audit_total_tokens: Option<u64>,
}

/// Aggregate funnel counts across pipeline stages.
#[derive(Serialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct FunnelCounts {
    /// Total canons evaluated during `discover` (omitted on legacy caseloads).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corpus_count: Option<usize>,
    /// Canons deterministically pruned during `discover` (`corpus_count - candidates`), when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub untriggered: Option<usize>,
    /// Candidate canons matched during `discover`.
    pub candidates: usize,
    /// Active cases opened during `docket`.
    pub docketed: usize,
    /// Candidate canons dismissed during `docket`.
    pub dismissed: usize,
    /// Active cases retaining at least one admitted exhibit in `admit`.
    pub admitted_cases: usize,
    /// Docketed cases excluded due to zero admitted exhibits.
    pub excluded_cases: usize,
    /// Total admitted exhibits across all active cases.
    pub admitted_exhibits: usize,
    /// Total excluded exhibits across all docketed cases.
    pub excluded_exhibits: usize,
    /// Cases cleared on the papers during `vet`.
    pub vetted: usize,
    /// Cases bound over for generative `audit` trials.
    pub contested: usize,
    /// Contested trials that passed `audit`.
    pub audit_passed: usize,
    /// Contested trials that failed `audit`.
    pub audit_failed: usize,
}

/// Resolved effective decision thresholds for heuristic pipeline stages,
/// preferring values persisted on `Caseload` and falling back to stage defaults
/// when projecting legacy caseloads.
#[derive(Serialize, Debug, Clone, Copy, PartialEq)]
pub struct StageThresholds {
    /// Effective `docket` colorability threshold in `[0.0, 1.0]`.
    pub docket: f64,
    /// Effective `admit` admissibility threshold in `[0.0, 1.0]`.
    pub admit: f64,
    /// Effective `vet` direct-compliance threshold in `[0.0, 1.0]`.
    pub vet: f64,
    /// Effective `vet` exception-claim escalation threshold in `[0.0, 1.0]`.
    pub vet_exception: f64,
    /// Effective `audit` substantive compliance threshold in `[0.0, 1.0]`.
    pub audit: f64,
}

impl StageThresholds {
    fn from_caseload(caseload: &Caseload) -> Self {
        Self {
            docket: caseload
                .docket
                .as_ref()
                .and_then(|x| x.threshold)
                .unwrap_or(DEFAULT_DOCKET_THRESHOLD),
            admit: caseload
                .evidence
                .as_ref()
                .and_then(|x| x.threshold)
                .unwrap_or(DEFAULT_ADMIT_THRESHOLD),
            vet: caseload
                .vetting
                .as_ref()
                .and_then(|x| x.threshold)
                .unwrap_or(DEFAULT_VET_THRESHOLD),
            vet_exception: caseload
                .vetting
                .as_ref()
                .and_then(|x| x.exception_threshold)
                .unwrap_or(DEFAULT_VET_EXCEPTION_THRESHOLD),
            audit: caseload
                .verdict
                .as_ref()
                .and_then(|x| x.threshold)
                .unwrap_or(DEFAULT_AUDIT_THRESHOLD),
        }
    }
}

impl Default for StageThresholds {
    fn default() -> Self {
        Self::from_caseload(&Caseload::default())
    }
}

/// Pure, deterministic view-model projected from a `Caseload` and optional `TelemetryEvent` slice.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct ReportModel {
    /// Pull request title from `.intake`, if present.
    pub pr_title: Option<String>,
    /// Overall verdict status (`Some(Pass/Fail)` when `.verdict` is present).
    pub verdict_status: Option<VerdictStatus>,
    /// Human-readable verdict summary from `.verdict`, if present.
    pub verdict_summary: Option<String>,
    /// Sorted list of target/modified file paths plus any metadata planes seen in `admit`.
    pub exhibit_columns: Vec<String>,
    /// Map from repository-relative file path to its unified diff patch from `.intake.diffs`.
    pub diff_patches: BTreeMap<String, String>,
    /// Total modified files ingested in `.intake`.
    pub modified_files: usize,
    /// Resolved effective stage thresholds (from `Caseload`, falling back to stage defaults).
    pub thresholds: StageThresholds,
    /// Aggregate funnel counts across executed stages.
    pub funnel: FunnelCounts,
    /// All projected candidate canons sorted deterministically by severity and score.
    pub canons: Vec<CanonLifecycle>,
    /// Optional operational telemetry summary joined from `--telemetry`.
    pub telemetry: Option<TelemetrySummary>,
}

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
        ..FunnelCounts::default()
    };

    for id in candidate_ids {
        let lc = project_canon(
            &id,
            caseload,
            &adjudications,
            &audit_calls,
            &mut exhibit_set,
        );
        accumulate_funnel(&lc, &mut funnel);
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

    let thresholds = StageThresholds::from_caseload(caseload);

    ReportModel {
        pr_title,
        verdict_status: caseload.verdict.as_ref().map(|v| v.status),
        verdict_summary: caseload.verdict.as_ref().map(|v| v.summary.clone()),
        exhibit_columns: exhibit_set.into_iter().collect(),
        diff_patches,
        modified_files,
        thresholds,
        funnel,
        canons,
        telemetry: telemetry_summary,
    }
}

fn collect_canon_ids(caseload: &Caseload) -> Vec<String> {
    let mut ids = BTreeSet::new();
    if let Some(disc) = &caseload.discovery {
        ids.extend(disc.candidate_canons.iter().cloned());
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
    adjudications: &BTreeMap<&str, &CanonAdjudication>,
    audit_calls: &BTreeMap<String, (u64, u64)>,
    exhibit_set: &mut BTreeSet<String>,
) -> CanonLifecycle {
    let dk = caseload.docket.as_ref().and_then(|d| d.cases.get(id));
    let docket_score = dk.map(|x| x.colorability_score);
    let docketed = dk.is_some_and(|x| x.colorability_status == ColorabilityStatus::Docketed);

    let exhibits: Vec<ExhibitEntry> = caseload
        .evidence
        .as_ref()
        .and_then(|ev| ev.exhibits.get(id))
        .map(|list| {
            list.iter()
                .map(|e| {
                    exhibit_set.insert(e.file_path.clone());
                    ExhibitEntry {
                        exhibit_path: e.file_path.clone(),
                        admissibility_score: e.admissibility_score,
                        admitted: e.admissibility_status == AdmissibilityStatus::Admitted,
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    let vt = caseload.vetting.as_ref().and_then(|v| v.cases.get(id));
    let vet_score = vt.map(|x| x.vetting_score);
    let vet_exception_score = vt.and_then(|x| x.exception_claim_score);
    let vetted = vt.map(|x| x.vetting_status == VettingStatus::Vetted);

    let adj = adjudications.get(id).copied();
    let is_contested_audit = adj.is_some() && (vetted == Some(false) || caseload.vetting.is_none());
    let audit_score = is_contested_audit
        .then(|| adj.map(|a| a.compliance_score))
        .flatten();
    let audit_status = is_contested_audit.then(|| adj.map(|a| a.status)).flatten();
    let audit_summary = is_contested_audit
        .then(|| adj.map(|a| a.compliance_summary.clone()))
        .flatten();
    let annotations = adj.map(|a| a.annotations.clone()).unwrap_or_default();

    let fate = derive_fate(caseload, docketed, &exhibits, vetted, audit_status);
    let (audit_latency_ms, audit_total_tokens) = audit_calls
        .get(id)
        .map(|&(ms, tok)| (Some(ms), Some(tok)))
        .unwrap_or((None, None));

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
        vetted,
        audit_score,
        audit_status,
        audit_summary,
        annotations,
        audit_latency_ms,
        audit_total_tokens,
    }
}

fn derive_fate(
    caseload: &Caseload,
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
    if caseload.docket.is_some() && !docketed {
        return CanonFate::DocketDismissed;
    }
    CanonFate::Pending
}

fn accumulate_funnel(lc: &CanonLifecycle, funnel: &mut FunnelCounts) {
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
        Some(true) => funnel.vetted += 1,
        Some(false) => funnel.contested += 1,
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
    id.strip_prefix("builtin:")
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
