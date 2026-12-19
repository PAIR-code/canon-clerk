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

use super::telemetry_join::TelemetrySummary;
use crate::admit::DEFAULT_ADMIT_THRESHOLD;
use crate::audit::DEFAULT_AUDIT_THRESHOLD;
use crate::caseload::{
    Caseload, CaseloadClassification, CodeAnnotation, DEFAULT_CLASSIFY_THRESHOLD,
    ExhibitChunkAssessment, ExhibitVettingScores, VerdictStatus,
};
use crate::docket::DEFAULT_DOCKET_THRESHOLD;
use crate::vet::{
    DEFAULT_VET_CONSTRUCT_PRESENT_THRESHOLD, DEFAULT_VET_EXCEPTION_SATISFIED_THRESHOLD,
    DEFAULT_VET_EXCEPTION_THRESHOLD, DEFAULT_VET_THRESHOLD,
};
use serde::Serialize;
use std::collections::BTreeMap;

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
    /// Pruned during `classify` because zero exhibits matched `semantic-class:` rules.
    ClassifyPruned,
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
            Self::ClassifyPruned => "classify_pruned",
            Self::Pending => "pending",
        }
    }
}

/// Per-exhibit admissibility and optional vetting record projected for a single canon.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct ExhibitEntry {
    /// Exhibit file path or filing metadata plane identifier (e.g., `pr_title`).
    pub exhibit_path: String,
    /// Continuous admissibility score in `[0.0, 1.0]`.
    pub admissibility_score: f64,
    /// Admitted vs. excluded status.
    pub admitted: bool,
    /// Optional per-chunk admissibility scores when an oversized exhibit was partitioned into
    /// multiple bounded chunks (`total_chunks > 1`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chunks: Vec<ExhibitChunkAssessment>,
    /// Optional per-file discriminative `vet` scores when persisted on `Caseload.vetting`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vet_scores: Option<ExhibitVettingScores>,
    /// Whether `vet` left this exhibit contested (`true`) or cleared it (`false`); `None` when
    /// `vet` did not record per-exhibit scores for this exhibit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vet_contested: Option<bool>,
}

impl ExhibitEntry {
    /// Returns the 1-based `chunk_index` of the max-pooled peak chunk (highest
    /// `admissibility_score`, breaking ties by lowest `chunk_index` to match `admit` aggregation),
    /// or `None` when unchunked.
    pub(crate) fn peak_chunk_index(&self) -> Option<usize> {
        self.chunks
            .iter()
            .max_by(|a, b| {
                a.admissibility_score
                    .total_cmp(&b.admissibility_score)
                    .then_with(|| b.chunk_index.cmp(&a.chunk_index))
            })
            .map(|c| c.chunk_index)
    }
    /// Derives per-exhibit `vet` clearance provenance when `self.vet_contested == Some(false)`
    /// using typed per-exhibit scores and `thresholds`.
    pub(crate) fn vet_clearance(&self, thresholds: &StageThresholds) -> Option<VetClearance> {
        if self.vet_contested != Some(false) {
            return None;
        }
        let scores = self.vet_scores.as_ref()?;
        if scores
            .construct_present_score
            .is_some_and(|present| present < thresholds.vet_construct_present)
        {
            return Some(VetClearance::ConstructAbsent);
        }
        if scores.vetting_score >= thresholds.vet
            && scores
                .exception_claim_score
                .is_none_or(|exc| exc < thresholds.vet_exception)
        {
            return Some(VetClearance::DirectCompliance);
        }
        if scores
            .exception_satisfied_score
            .is_some_and(|sat| sat >= thresholds.vet_exception_satisfied)
        {
            return Some(VetClearance::VerifiedException);
        }
        Some(VetClearance::Mixed)
    }

    /// Derives per-exhibit `vet` contestation provenance when `self.vet_contested == Some(true)`.
    pub(crate) fn vet_contestation(&self, thresholds: &StageThresholds) -> Option<VetContestation> {
        if self.vet_contested != Some(true) {
            return None;
        }
        let scores = self.vet_scores.as_ref()?;
        let direct_ok = scores.vetting_score >= thresholds.vet;
        let exception_claimed = scores
            .exception_claim_score
            .is_some_and(|exc| exc >= thresholds.vet_exception);
        let exception_unverified = scores
            .exception_satisfied_score
            .is_none_or(|sat| sat < thresholds.vet_exception_satisfied);
        if direct_ok && exception_claimed && exception_unverified {
            return Some(VetContestation::UnverifiedException);
        }
        Some(VetContestation::InsufficientEvidence)
    }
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
    /// Optional discriminative governed-construct presence score from `vet`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vet_construct_present_score: Option<f64>,
    /// Optional statute-aware exception-satisfaction score from `vet`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vet_exception_satisfied_score: Option<f64>,
    /// Whether `vet` cleared (`true`) or contested (`false`) this case.
    pub vetted: Option<bool>,
    /// Substantive `audit` compliance score, if adjudicated in `audit`.
    pub audit_score: Option<f64>,
    /// Substantive `audit` pass/fail status, if adjudicated in `audit`.
    pub audit_status: Option<VerdictStatus>,
    /// Substantive `audit` compliance summary prose.
    pub audit_summary: Option<String>,
    /// Optional concise, actionable contributor remediation guidance from `audit`.
    /// `None` when `audit` did not run, when the adjudication passed/was excused, or when no
    /// remediation was provided; omitted from serialized JSON when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audit_remediation: Option<String>,
    /// Structured source-line annotations from `audit`.
    pub annotations: Vec<CodeAnnotation>,
    /// Per-canon `audit` call latency in milliseconds from `--telemetry`, if joined.
    pub audit_latency_ms: Option<u64>,
    /// Per-canon `audit` total token count from `--telemetry`, if joined.
    pub audit_total_tokens: Option<u64>,
}

/// Derived prima facie `vet` clearance provenance for a vetted canon, inferred purely
/// from typed scores and effective [`StageThresholds`] (never by parsing prose).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VetClearance {
    /// Cleared because governed construct presence fell below `vet_construct_present`.
    ConstructAbsent,
    /// Cleared via direct compliance (`vet_score >= vet`) without exception escalation.
    DirectCompliance,
    /// Cleared via verified declared exception (`vet_exception_satisfied_score >= vet_exception_satisfied`).
    VerifiedException,
    /// Vetted case where no single aggregate gate fired (e.g., multi-slice mixed clearance paths).
    Mixed,
}

impl VetClearance {
    /// Concise human-readable clearance label for badges and chart tooltips.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::ConstructAbsent => "vetted · absent",
            Self::VerifiedException => "vetted · exc sat",
            Self::DirectCompliance | Self::Mixed => "vetted",
        }
    }
}

/// Derived `vet` contestation provenance for a contested canon, inferred purely
/// from typed scores and effective [`StageThresholds`] (never by parsing prose).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VetContestation {
    /// Contested solely because `vet_exception_score >= vet_exception` without a satisfied
    /// exception while direct compliance met the prima facie bar (`vet_score >= vet`).
    UnverifiedException,
    /// Contested because `vet_score < vet` (or `None`), or because no unverified exception
    /// alone explains the contest. Takes precedence on dual-trigger contests.
    InsufficientEvidence,
}

impl CanonLifecycle {
    /// Derives clearance provenance when `self.vetted == Some(true)` using typed scores and `thresholds`.
    pub(crate) fn vet_clearance(&self, thresholds: &StageThresholds) -> Option<VetClearance> {
        if self.vetted != Some(true) {
            return None;
        }
        if self
            .vet_construct_present_score
            .is_some_and(|present| present < thresholds.vet_construct_present)
        {
            return Some(VetClearance::ConstructAbsent);
        }
        if self
            .vet_score
            .is_some_and(|direct| direct >= thresholds.vet)
            && self
                .vet_exception_score
                .is_none_or(|exc| exc < thresholds.vet_exception)
        {
            return Some(VetClearance::DirectCompliance);
        }
        if self
            .vet_exception_satisfied_score
            .is_some_and(|sat| sat >= thresholds.vet_exception_satisfied)
        {
            return Some(VetClearance::VerifiedException);
        }
        Some(VetClearance::Mixed)
    }

    /// Derives contestation provenance when `self.vetted == Some(false)` using typed scores and `thresholds`.
    pub(crate) fn vet_contestation(&self, thresholds: &StageThresholds) -> Option<VetContestation> {
        if self.vetted != Some(false) {
            return None;
        }
        let direct_ok = self
            .vet_score
            .is_some_and(|direct| direct >= thresholds.vet);
        let exception_claimed = self
            .vet_exception_score
            .is_some_and(|exc| exc >= thresholds.vet_exception);
        let exception_unverified = self
            .vet_exception_satisfied_score
            .is_none_or(|sat| sat < thresholds.vet_exception_satisfied);
        if direct_ok && exception_claimed && exception_unverified {
            return Some(VetContestation::UnverifiedException);
        }
        Some(VetContestation::InsufficientEvidence)
    }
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
    /// Candidate canons forwarded past `classify` into `docket` (omitted when pipeline `classify` did not run).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub classify_forwarded: Option<usize>,
    /// Candidate canons pruned during `classify` by `semantic-class:` rules (omitted when pipeline `classify` did not run).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub classify_pruned: Option<usize>,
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
    /// Contested cases escalated for insufficient direct-compliance evidence (takes precedence on dual triggers).
    pub vet_insufficient_evidence: usize,
    /// Contested cases escalated solely for an unverified exception claim (direct compliance passed).
    pub vet_unverified_exception: usize,
    /// Vetted cases cleared via direct compliance (including multi-slice mixed clearance paths).
    pub vet_prima_facie_compliant: usize,
    /// Vetted cases cleared via verified declared exception satisfaction.
    pub vet_exception_satisfied: usize,
    /// Vetted cases cleared because the governed construct was absent.
    pub vet_de_facto_compliant: usize,
    /// Contested trials that passed `audit`.
    pub audit_passed: usize,
    /// Contested trials that failed `audit`.
    pub audit_failed: usize,
    /// Insufficient-evidence contested trials that passed `audit`.
    pub audit_insufficient_passed: usize,
    /// Insufficient-evidence contested trials that failed `audit`.
    pub audit_insufficient_failed: usize,
    /// Unverified-exception contested trials that passed `audit`.
    pub audit_exception_passed: usize,
    /// Unverified-exception contested trials that failed `audit`.
    pub audit_exception_failed: usize,
}

/// Resolved effective decision thresholds for heuristic pipeline stages,
/// preferring values persisted on `Caseload` and falling back to stage defaults
/// when projecting legacy caseloads.
#[derive(Serialize, Debug, Clone, Copy, PartialEq)]
pub struct StageThresholds {
    /// Effective `classify` semantic classification threshold in `[0.0, 1.0]`.
    pub classify: f64,
    /// Effective `docket` colorability threshold in `[0.0, 1.0]`.
    pub docket: f64,
    /// Effective `admit` admissibility threshold in `[0.0, 1.0]`.
    pub admit: f64,
    /// Effective `vet` direct-compliance threshold in `[0.0, 1.0]`.
    pub vet: f64,
    /// Effective `vet` exception-claim escalation threshold in `[0.0, 1.0]`.
    pub vet_exception: f64,
    /// Effective `vet` governed-construct absence clearance threshold in `[0.0, 1.0]`.
    pub vet_construct_present: f64,
    /// Effective `vet` statute-aware exception-satisfaction clearance threshold in `[0.0, 1.0]`.
    pub vet_exception_satisfied: f64,
    /// Effective `audit` substantive compliance threshold in `[0.0, 1.0]`.
    pub audit: f64,
}

impl StageThresholds {
    pub(super) fn from_caseload(caseload: &Caseload) -> Self {
        Self {
            classify: caseload
                .classification
                .as_ref()
                .map_or(DEFAULT_CLASSIFY_THRESHOLD, |x| x.threshold),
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
            vet_construct_present: caseload
                .vetting
                .as_ref()
                .and_then(|x| x.construct_present_threshold)
                .unwrap_or(DEFAULT_VET_CONSTRUCT_PRESENT_THRESHOLD),
            vet_exception_satisfied: caseload
                .vetting
                .as_ref()
                .and_then(|x| x.exception_satisfied_threshold)
                .unwrap_or(DEFAULT_VET_EXCEPTION_SATISFIED_THRESHOLD),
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

/// Pipeline stages recorded as executed in the projected `Caseload`.
#[derive(Serialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExecutedStages {
    /// Whether the `discover` stage executed.
    pub discover: bool,
    /// Whether the `classify` stage executed.
    pub classify: bool,
    /// Whether the `docket` stage executed.
    pub docket: bool,
    /// Whether the `admit` stage executed.
    pub admit: bool,
    /// Whether the `vet` stage executed.
    pub vet: bool,
    /// Whether the `audit` stage executed.
    pub audit: bool,
}

impl ExecutedStages {
    pub(super) fn from_caseload(caseload: &Caseload) -> Self {
        Self {
            discover: caseload.discovery.is_some(),
            classify: caseload.classification.is_some(),
            docket: caseload.docket.is_some(),
            admit: caseload.evidence.is_some(),
            vet: caseload.vetting.is_some(),
            audit: caseload.verdict.is_some(),
        }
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
    /// Pipeline stages recorded as executed in the projected `Caseload`.
    pub executed_stages: ExecutedStages,
    /// Aggregate funnel counts across executed stages.
    pub funnel: FunnelCounts,
    /// All projected candidate canons sorted deterministically by severity and score.
    pub canons: Vec<CanonLifecycle>,
    /// Optional semantic exhibit classification scores and effective threshold from `.classification`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub classification: Option<CaseloadClassification>,
    /// Optional operational telemetry summary joined from `--telemetry`.
    pub telemetry: Option<TelemetrySummary>,
}
