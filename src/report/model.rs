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
use crate::caseload::{Caseload, CodeAnnotation, VerdictStatus};
use crate::docket::DEFAULT_DOCKET_THRESHOLD;
use crate::vet::{DEFAULT_VET_EXCEPTION_THRESHOLD, DEFAULT_VET_THRESHOLD};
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
    pub(super) fn from_caseload(caseload: &Caseload) -> Self {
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
