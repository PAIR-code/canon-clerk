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

//! Data plane models for the `.dismissal` namespace (`docs/architecture/nodes/dismiss.md` §3).

use super::vetting_types::{
    canonical_score_bits, deserialize_optional_vetting_score, deserialize_sorted_string_list,
    deserialize_vetting_score, serialize_optional_vetting_score, serialize_sorted_string_list,
    serialize_vetting_score,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Closed disposition for a single admitted exhibit during `dismiss` (`docs/architecture/nodes/dismiss.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum ExhibitDisposition {
    /// Exhibit dropped at `dismiss` (construct absent, diff-unaffected, or sanctioned `Exception`).
    Dismissed,
    /// Exhibit retained for prima facie merits vetting in `vet`.
    Retained,
    /// Exhibit escalated directly to substantive adjudication (`audit`) due to an unsanctioned exception claim.
    Escalated,
}

impl ExhibitDisposition {
    /// Returns the canonical wire representation (`"dismissed"`, `"retained"`, or `"escalated"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dismissed => "dismissed",
            Self::Retained => "retained",
            Self::Escalated => "escalated",
        }
    }
}

/// Closed case-level disposition produced by `dismiss` (`docs/architecture/nodes/dismiss.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum CaseDismissalDisposition {
    /// All exhibits dismissed; case is dropped from the funnel.
    Dismissed,
    /// One or more exhibits retained for `vet` (may also have sibling exhibits escalated to `audit`).
    Retained,
    /// Zero exhibits retained and one or more exhibits escalated directly to `audit` (bypasses `vet`).
    Escalated,
}

impl CaseDismissalDisposition {
    /// Returns the canonical wire representation (`"dismissed"`, `"retained"`, or `"escalated"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dismissed => "dismissed",
            Self::Retained => "retained",
            Self::Escalated => "escalated",
        }
    }
}

/// Closed reason justifying why an exhibit or case was dismissed (`docs/architecture/nodes/dismiss.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum DismissalReason {
    /// Governed construct or trigger condition is absent/untouched.
    ConstructAbsent,
    /// On a diff filing, the `+`/`-` diff lines did not introduce, modify, remove, or trigger the governed construct.
    DiffUnaffected,
    /// A declared `Exception` clause is objectively evidenced and satisfied.
    SanctionedException,
}

impl DismissalReason {
    /// Returns the canonical wire representation (`"construct_absent"`, `"diff_unaffected"`, or `"sanctioned_exception"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ConstructAbsent => "construct_absent",
            Self::DiffUnaffected => "diff_unaffected",
            Self::SanctionedException => "sanctioned_exception",
        }
    }
}

/// Per-clause discriminative scores for a single declared `Exception` clause (`docs/architecture/nodes/dismiss.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ExceptionClauseScores {
    /// Zero-based index into the canon's declared `Exception` clauses.
    pub clause_index: usize,
    /// Probability in `[0.0, 1.0]` that this declared `Exception` clause is claimed/invoked.
    #[serde(
        serialize_with = "serialize_vetting_score",
        deserialize_with = "deserialize_vetting_score"
    )]
    pub claimed_score: f64,
    /// Probability in `[0.0, 1.0]` that every deviation is objectively satisfied by this clause.
    #[serde(
        serialize_with = "serialize_vetting_score",
        deserialize_with = "deserialize_vetting_score"
    )]
    pub satisfied_score: f64,
}

impl PartialEq for ExceptionClauseScores {
    fn eq(&self, other: &Self) -> bool {
        self.clause_index == other.clause_index
            && canonical_score_bits(self.claimed_score) == canonical_score_bits(other.claimed_score)
            && canonical_score_bits(self.satisfied_score)
                == canonical_score_bits(other.satisfied_score)
    }
}

impl Eq for ExceptionClauseScores {}

/// Per-exhibit dismissal assessment for a single admitted file exhibit (`docs/architecture/nodes/dismiss.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ExhibitDismissalAssessment {
    /// Exhibit disposition (`"dismissed"`, `"retained"`, or `"escalated"`).
    pub disposition: ExhibitDisposition,
    /// Dismissal reason when `disposition == Dismissed`; omitted otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dismissal_reason: Option<DismissalReason>,
    /// 1-based declared `Exception` clause number when `dismissal_reason == Some(SanctionedException)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_exception_clause: Option<usize>,
    /// Governed-construct presence score in `[0.0, 1.0]`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub construct_present_score: Option<f64>,
    /// Diff-triggered governed-construct touch score in `[0.0, 1.0]` (diff filings only).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub diff_triggered_score: Option<f64>,
    /// Disjunctive maximum exception-claim score across generic and per-clause claim hypotheses in `[0.0, 1.0]`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub exception_claim_score: Option<f64>,
    /// Maximum per-clause exception-satisfaction score in `[0.0, 1.0]` (canons with `>= 1` `Exception` clause).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub exception_satisfied_score: Option<f64>,
    /// Per-clause exception claim and satisfaction scores in clause index order (empty when canon has 0 `Exception` clauses).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exception_clauses: Vec<ExceptionClauseScores>,
}

impl PartialEq for ExhibitDismissalAssessment {
    fn eq(&self, other: &Self) -> bool {
        self.disposition == other.disposition
            && self.dismissal_reason == other.dismissal_reason
            && self.matched_exception_clause == other.matched_exception_clause
            && self.construct_present_score.map(canonical_score_bits)
                == other.construct_present_score.map(canonical_score_bits)
            && self.diff_triggered_score.map(canonical_score_bits)
                == other.diff_triggered_score.map(canonical_score_bits)
            && self.exception_claim_score.map(canonical_score_bits)
                == other.exception_claim_score.map(canonical_score_bits)
            && self.exception_satisfied_score.map(canonical_score_bits)
                == other.exception_satisfied_score.map(canonical_score_bits)
            && self.exception_clauses == other.exception_clauses
    }
}

impl Eq for ExhibitDismissalAssessment {}

/// Pre-trial procedural dismissal and exemption assessment for a single active case (`docs/architecture/nodes/dismiss.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct CanonDismissalAssessment {
    /// Deterministic rationale and score summary explaining the dismissal/routing disposition.
    pub dismissal_summary: String,
    /// Case-level disposition (`"dismissed"`, `"retained"`, or `"escalated"`).
    pub disposition: CaseDismissalDisposition,
    /// Primary dismissal reason when `disposition == Dismissed`; omitted otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dismissal_reason: Option<DismissalReason>,
    /// 1-based declared `Exception` clause number when `dismissal_reason == Some(SanctionedException)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_exception_clause: Option<usize>,
    /// Conservative disjunctive maximum governed-construct presence score across slices/files.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub construct_present_score: Option<f64>,
    /// Conservative disjunctive maximum diff-triggered governed-construct touch score across slices/files (diff filings only).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub diff_triggered_score: Option<f64>,
    /// Conservative disjunctive maximum exception-claim score across slices/files/clauses.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub exception_claim_score: Option<f64>,
    /// Conservative conjunctive minimum across slices of per-clause max exception-satisfaction score.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub exception_satisfied_score: Option<f64>,
    /// Per-clause exception scores aggregated across slices (empty when canon has 0 `Exception` clauses).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exception_clauses: Vec<ExceptionClauseScores>,
    /// Per-file dismissal assessments keyed by admitted file exhibit path.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub exhibits: BTreeMap<String, ExhibitDismissalAssessment>,
    /// Stably sorted admitted file exhibit paths dropped at `dismiss`.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        serialize_with = "serialize_sorted_string_list",
        deserialize_with = "deserialize_sorted_string_list"
    )]
    pub dismissed_exhibits: Vec<String>,
    /// Stably sorted admitted file exhibit paths forwarded to `vet`.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        serialize_with = "serialize_sorted_string_list",
        deserialize_with = "deserialize_sorted_string_list"
    )]
    pub retained_exhibits: Vec<String>,
    /// Stably sorted admitted file exhibit paths escalated directly to `audit`.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        serialize_with = "serialize_sorted_string_list",
        deserialize_with = "deserialize_sorted_string_list"
    )]
    pub escalated_exhibits: Vec<String>,
}

impl PartialEq for CanonDismissalAssessment {
    fn eq(&self, other: &Self) -> bool {
        self.dismissal_summary == other.dismissal_summary
            && self.disposition == other.disposition
            && self.dismissal_reason == other.dismissal_reason
            && self.matched_exception_clause == other.matched_exception_clause
            && self.construct_present_score.map(canonical_score_bits)
                == other.construct_present_score.map(canonical_score_bits)
            && self.diff_triggered_score.map(canonical_score_bits)
                == other.diff_triggered_score.map(canonical_score_bits)
            && self.exception_claim_score.map(canonical_score_bits)
                == other.exception_claim_score.map(canonical_score_bits)
            && self.exception_satisfied_score.map(canonical_score_bits)
                == other.exception_satisfied_score.map(canonical_score_bits)
            && self.exception_clauses == other.exception_clauses
            && self.exhibits == other.exhibits
            && self.dismissed_exhibits == other.dismissed_exhibits
            && self.retained_exhibits == other.retained_exhibits
            && self.escalated_exhibits == other.escalated_exhibits
    }
}

impl Eq for CanonDismissalAssessment {}

/// Pre-trial procedural dismissal and exemption screening results captured during `dismiss`
/// (`docs/architecture/nodes/dismiss.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct CaseloadDismissal {
    /// Deterministic per-case dismissal assessments keyed by active canon identifier (`canon_path`).
    #[serde(default)]
    pub cases: BTreeMap<String, CanonDismissalAssessment>,
    /// Stably sorted canon identifiers dropped at `dismiss` (`disposition == Dismissed`).
    #[serde(default, deserialize_with = "deserialize_sorted_string_list")]
    pub dismissed_cases: Vec<String>,
    /// Stably sorted canon identifiers with exhibits (or metadata-only cases) proceeding to `vet`.
    #[serde(default, deserialize_with = "deserialize_sorted_string_list")]
    pub retained_cases: Vec<String>,
    /// Stably sorted canon identifiers with exhibits (or metadata-only cases) bypassing `vet` straight to `audit`.
    #[serde(default, deserialize_with = "deserialize_sorted_string_list")]
    pub escalated_cases: Vec<String>,
    /// Effective governed-construct absence threshold applied during `dismiss`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub construct_present_threshold: Option<f64>,
    /// Effective diff-unaffected dismissal threshold applied during `dismiss`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub diff_triggered_threshold: Option<f64>,
    /// Effective exception-claim escalation threshold applied during `dismiss`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub exception_claim_threshold: Option<f64>,
    /// Effective statute-aware exception-satisfaction dismissal threshold applied during `dismiss`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub exception_satisfied_threshold: Option<f64>,
}

impl PartialEq for CaseloadDismissal {
    fn eq(&self, other: &Self) -> bool {
        self.cases == other.cases
            && self.dismissed_cases == other.dismissed_cases
            && self.retained_cases == other.retained_cases
            && self.escalated_cases == other.escalated_cases
            && self.construct_present_threshold.map(canonical_score_bits)
                == other.construct_present_threshold.map(canonical_score_bits)
            && self.diff_triggered_threshold.map(canonical_score_bits)
                == other.diff_triggered_threshold.map(canonical_score_bits)
            && self.exception_claim_threshold.map(canonical_score_bits)
                == other.exception_claim_threshold.map(canonical_score_bits)
            && self.exception_satisfied_threshold.map(canonical_score_bits)
                == other
                    .exception_satisfied_threshold
                    .map(canonical_score_bits)
    }
}

impl Eq for CaseloadDismissal {}

impl CaseloadDismissal {
    /// Constructs a [`CaseloadDismissal`] from per-case `cases`, canonicalizing exhibit lists
    /// and deriving `dismissed_cases`, `retained_cases`, and `escalated_cases` in deterministic
    /// lexicographical order.
    pub fn from_cases(mut cases: BTreeMap<String, CanonDismissalAssessment>) -> Self {
        let mut dismissed_cases = Vec::new();
        let mut retained_cases = Vec::new();
        let mut escalated_cases = Vec::new();

        for (canon_ref, assessment) in &mut cases {
            assessment.dismissed_exhibits.sort();
            assessment.dismissed_exhibits.dedup();
            assessment.retained_exhibits.sort();
            assessment.retained_exhibits.dedup();
            assessment.escalated_exhibits.sort();
            assessment.escalated_exhibits.dedup();

            match assessment.disposition {
                CaseDismissalDisposition::Dismissed => {
                    dismissed_cases.push(canon_ref.clone());
                }
                CaseDismissalDisposition::Retained => {
                    retained_cases.push(canon_ref.clone());
                    if !assessment.escalated_exhibits.is_empty() {
                        escalated_cases.push(canon_ref.clone());
                    }
                }
                CaseDismissalDisposition::Escalated => {
                    escalated_cases.push(canon_ref.clone());
                }
            }
        }

        Self {
            cases,
            dismissed_cases,
            retained_cases,
            escalated_cases,
            construct_present_threshold: None,
            diff_triggered_threshold: None,
            exception_claim_threshold: None,
            exception_satisfied_threshold: None,
        }
    }

    /// Attaches the effective governed-construct presence threshold applied during `dismiss`.
    pub fn with_construct_present_threshold(mut self, threshold: f64) -> Self {
        self.construct_present_threshold = Some(if threshold == 0.0 { 0.0 } else { threshold });
        self
    }

    /// Attaches the effective diff-triggered threshold applied during `dismiss`.
    pub fn with_diff_triggered_threshold(mut self, threshold: f64) -> Self {
        self.diff_triggered_threshold = Some(if threshold == 0.0 { 0.0 } else { threshold });
        self
    }

    /// Attaches the effective exception-claim escalation threshold applied during `dismiss`.
    pub fn with_exception_claim_threshold(mut self, threshold: f64) -> Self {
        self.exception_claim_threshold = Some(if threshold == 0.0 { 0.0 } else { threshold });
        self
    }

    /// Attaches the effective exception-satisfaction dismissal threshold applied during `dismiss`.
    pub fn with_exception_satisfied_threshold(mut self, threshold: f64) -> Self {
        self.exception_satisfied_threshold = Some(if threshold == 0.0 { 0.0 } else { threshold });
        self
    }

    /// Returns `true` when zero cases survive for either `vet` or `audit`.
    pub fn is_all_dismissed(&self) -> bool {
        self.retained_cases.is_empty() && self.escalated_cases.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caseload::Caseload;

    #[test]
    fn test_caseload_dismissal_round_trip_and_mixed_case_partitioning() {
        let mut cases = BTreeMap::new();
        cases.insert(
            ".canons/a-dismissed.md".to_string(),
            CanonDismissalAssessment {
                dismissal_summary: "Dismissed (construct absent).".to_string(),
                disposition: CaseDismissalDisposition::Dismissed,
                dismissal_reason: Some(DismissalReason::ConstructAbsent),
                matched_exception_clause: None,
                construct_present_score: Some(0.05),
                diff_triggered_score: None,
                exception_claim_score: Some(0.02),
                exception_satisfied_score: None,
                exception_clauses: Vec::new(),
                exhibits: BTreeMap::new(),
                dismissed_exhibits: vec!["src/a.rs".to_string()],
                retained_exhibits: Vec::new(),
                escalated_exhibits: Vec::new(),
            },
        );
        cases.insert(
            ".canons/b-mixed.md".to_string(),
            CanonDismissalAssessment {
                dismissal_summary: "1 retained, 1 escalated.".to_string(),
                disposition: CaseDismissalDisposition::Retained,
                dismissal_reason: None,
                matched_exception_clause: None,
                construct_present_score: Some(0.92),
                diff_triggered_score: Some(0.85),
                exception_claim_score: Some(0.88),
                exception_satisfied_score: Some(0.10),
                exception_clauses: vec![ExceptionClauseScores {
                    clause_index: 0,
                    claimed_score: 0.88,
                    satisfied_score: 0.10,
                }],
                exhibits: BTreeMap::new(),
                dismissed_exhibits: Vec::new(),
                retained_exhibits: vec!["src/clean.rs".to_string()],
                escalated_exhibits: vec!["src/waiver.rs".to_string()],
            },
        );
        cases.insert(
            ".canons/c-escalated.md".to_string(),
            CanonDismissalAssessment {
                dismissal_summary: "Escalated (unsanctioned exception).".to_string(),
                disposition: CaseDismissalDisposition::Escalated,
                dismissal_reason: None,
                matched_exception_clause: None,
                construct_present_score: Some(0.95),
                diff_triggered_score: None,
                exception_claim_score: Some(0.91),
                exception_satisfied_score: None,
                exception_clauses: Vec::new(),
                exhibits: BTreeMap::new(),
                dismissed_exhibits: Vec::new(),
                retained_exhibits: Vec::new(),
                escalated_exhibits: vec!["src/c.rs".to_string()],
            },
        );

        let dismissal = CaseloadDismissal::from_cases(cases)
            .with_construct_present_threshold(0.15)
            .with_diff_triggered_threshold(0.15)
            .with_exception_claim_threshold(0.50)
            .with_exception_satisfied_threshold(0.85);

        assert!(!dismissal.is_all_dismissed());
        assert_eq!(dismissal.dismissed_cases, vec![".canons/a-dismissed.md"]);
        assert_eq!(dismissal.retained_cases, vec![".canons/b-mixed.md"]);
        assert_eq!(
            dismissal.escalated_cases,
            vec![".canons/b-mixed.md", ".canons/c-escalated.md"]
        );

        let caseload = Caseload::new().with_dismissal(dismissal);
        let encoded = serde_json::to_string(&caseload).expect("serialize dismissal caseload");
        let decoded: Caseload =
            serde_json::from_str(&encoded).expect("deserialize dismissal caseload");
        assert_eq!(decoded, caseload);
    }
}
