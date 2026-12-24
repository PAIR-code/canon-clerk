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

//! Data plane models for the `.vetting` namespace (`docs/architecture/nodes/vet.md` §3).

pub use super::vetting_types::{
    ContestedSpan, ExhibitVettingScores, VettingRevetOutcome, VettingStatus,
    canonicalize_contested_spans, normalize_vetting_score,
};
use super::vetting_types::{
    canonical_score_bits, deserialize_optional_vetting_score, deserialize_sorted_contested_spans,
    deserialize_sorted_string_list, deserialize_vetting_score, serialize_optional_vetting_score,
    serialize_sorted_contested_spans, serialize_sorted_string_list, serialize_vetting_score,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Prima facie compliance vetting assessment for a single active case (`docs/architecture/nodes/vet.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct CanonVettingAssessment {
    /// Rationale or discriminative model score summary justifying the prima facie compliance posture.
    pub vetting_summary: String,
    /// Continuous prima facie direct-compliance score in `[0.0, 1.0]`.
    #[serde(
        serialize_with = "serialize_vetting_score",
        deserialize_with = "deserialize_vetting_score"
    )]
    pub vetting_score: f64,
    /// Optional discriminative exception-claim/reliance score in `[0.0, 1.0]`; omitted when absent
    /// (e.g., standalone generative `vet` or oversized contests).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub exception_claim_score: Option<f64>,
    /// Optional discriminative governed-construct presence score in `[0.0, 1.0]` (disjunctive max
    /// across slices); omitted on legacy caseloads or oversized fail-safe contests.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub construct_present_score: Option<f64>,
    /// Optional statute-aware exception-satisfaction score in `[0.0, 1.0]` (conjunctive min across
    /// slices of each slice's per-clause max); omitted when the canon declares zero `Exception`
    /// clauses, on legacy caseloads, or on oversized fail-safe contests.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub exception_satisfied_score: Option<f64>,
    /// Optional discriminative diff-triggered violation score in `[0.0, 1.0]` (disjunctive max
    /// across slices/files); emitted strictly on diff filings and omitted on snapshot filings,
    /// legacy caseloads, or oversized fail-safe contests.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub diff_triggered_score: Option<f64>,
    /// Optional discriminative initial-vetting evidence-sufficiency score in `[0.0, 1.0]`
    /// (conjunctive min across initial slices); omitted on legacy caseloads or oversized fail-safe contests.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub evidence_sufficient_score: Option<f64>,
    /// Optional selective context-enriched re-vetting outcome; emitted strictly when
    /// context-enriched re-vetting was triggered for this case and omitted otherwise or on legacy caseloads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revet_outcome: Option<VettingRevetOutcome>,
    /// Deterministically derived prima facie compliance status (`"vetted"` or `"contested"`).
    pub vetting_status: VettingStatus,
    /// Deterministic per-file discriminative vetting scores keyed by admitted file exhibit path;
    /// omitted when empty (legacy caseloads, metadata-only cases, or oversized fail-safe contests).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub exhibit_scores: BTreeMap<String, ExhibitVettingScores>,
    /// Stably sorted contested file exhibit paths when discriminative vetting cleared a proper subset of
    /// exhibits (`vetting_status == Contested`); omitted when `"vetted"` or when all sliceable file exhibits are contested.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        serialize_with = "serialize_sorted_string_list",
        deserialize_with = "deserialize_sorted_string_list"
    )]
    pub contested_exhibits: Vec<String>,
    /// Deterministically sorted localized contested spans (`vetting_status == Contested`),
    /// ordered by `(path, start_line, end_line)` and omitted when `"vetted"` or empty.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        serialize_with = "serialize_sorted_contested_spans",
        deserialize_with = "deserialize_sorted_contested_spans"
    )]
    pub contested_spans: Vec<ContestedSpan>,
}

fn fold_exhibit_compliance_score(exhibit: &ExhibitVettingScores) -> f64 {
    let mut score = exhibit.vetting_score;
    if let Some(present) = exhibit.construct_present_score {
        score = score.max((1.0 - present).clamp(0.0, 1.0));
    }
    if let Some(exc_sat) = exhibit.exception_satisfied_score {
        score = score.max(exc_sat);
    }
    if let Some(diff_trig) = exhibit.diff_triggered_score {
        score = score.max((1.0 - diff_trig).clamp(0.0, 1.0));
    }
    if score == 0.0 { 0.0 } else { score }
}

impl CanonVettingAssessment {
    /// Returns the effective compliance score in `[0.0, 1.0]` for carrying a vetted case forward
    /// into downstream `audit` verdicts, reflecting the conjunctive minimum across per-exhibit
    /// strongest clearing signals (`exhibit_scores`) when populated, or falling back to case-level
    /// aggregate scores when `exhibit_scores` is empty.
    pub fn folded_compliance_score(&self) -> f64 {
        let score = if !self.exhibit_scores.is_empty() {
            self.exhibit_scores
                .values()
                .map(fold_exhibit_compliance_score)
                .fold(1.0_f64, f64::min)
        } else {
            let mut fallback = self.vetting_score;
            if let Some(present) = self.construct_present_score {
                fallback = fallback.max((1.0 - present).clamp(0.0, 1.0));
            }
            if let Some(exc_sat) = self.exception_satisfied_score {
                fallback = fallback.max(exc_sat);
            }
            if let Some(diff_trig) = self.diff_triggered_score {
                fallback = fallback.max((1.0 - diff_trig).clamp(0.0, 1.0));
            }
            fallback
        };
        if score == 0.0 { 0.0 } else { score }
    }
}

impl PartialEq for CanonVettingAssessment {
    fn eq(&self, other: &Self) -> bool {
        self.vetting_summary == other.vetting_summary
            && canonical_score_bits(self.vetting_score) == canonical_score_bits(other.vetting_score)
            && self.exception_claim_score.map(canonical_score_bits)
                == other.exception_claim_score.map(canonical_score_bits)
            && self.construct_present_score.map(canonical_score_bits)
                == other.construct_present_score.map(canonical_score_bits)
            && self.exception_satisfied_score.map(canonical_score_bits)
                == other.exception_satisfied_score.map(canonical_score_bits)
            && self.diff_triggered_score.map(canonical_score_bits)
                == other.diff_triggered_score.map(canonical_score_bits)
            && self.evidence_sufficient_score.map(canonical_score_bits)
                == other.evidence_sufficient_score.map(canonical_score_bits)
            && self.revet_outcome == other.revet_outcome
            && self.vetting_status == other.vetting_status
            && self.exhibit_scores == other.exhibit_scores
            && self.contested_exhibits == other.contested_exhibits
            && self.contested_spans == other.contested_spans
    }
}

impl Eq for CanonVettingAssessment {}

/// Prima facie compliance vetting assessments and case partition captured during `vet` (`docs/architecture/nodes/vet.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct CaseloadVetting {
    /// Deterministic per-case vetting assessments keyed by active canon identifier (`canon_path`).
    #[serde(default)]
    pub cases: BTreeMap<String, CanonVettingAssessment>,
    /// Stably sorted lexicographical list of canon identifiers whose `vetting_status` is `"vetted"`.
    #[serde(default, deserialize_with = "deserialize_sorted_string_list")]
    pub vetted_cases: Vec<String>,
    /// Stably sorted lexicographical list of canon identifiers whose `vetting_status` is `"contested"`.
    #[serde(default, deserialize_with = "deserialize_sorted_string_list")]
    pub contested_cases: Vec<String>,
    /// Optional effective direct-compliance decision threshold in `[0.0, 1.0]` applied during `vet`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub threshold: Option<f64>,
    /// Optional effective exception-claim escalation threshold in `[0.0, 1.0]` applied during `vet`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub exception_threshold: Option<f64>,
    /// Optional effective governed-construct absence clearance threshold in `[0.0, 1.0]` applied during `vet`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub construct_present_threshold: Option<f64>,
    /// Optional effective statute-aware exception-satisfaction clearance threshold in `[0.0, 1.0]` applied during `vet`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub exception_satisfied_threshold: Option<f64>,
    /// Optional effective diff-unaffected clearance threshold in `[0.0, 1.0]` applied during `vet`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub diff_triggered_threshold: Option<f64>,
    /// Optional effective context-enriched re-vet promotion threshold in `[0.0, 1.0]` applied during `vet`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub evidence_sufficient_threshold: Option<f64>,
}

impl PartialEq for CaseloadVetting {
    fn eq(&self, other: &Self) -> bool {
        self.cases == other.cases
            && self.vetted_cases == other.vetted_cases
            && self.contested_cases == other.contested_cases
            && self.threshold.map(canonical_score_bits) == other.threshold.map(canonical_score_bits)
            && self.exception_threshold.map(canonical_score_bits)
                == other.exception_threshold.map(canonical_score_bits)
            && self.construct_present_threshold.map(canonical_score_bits)
                == other.construct_present_threshold.map(canonical_score_bits)
            && self.exception_satisfied_threshold.map(canonical_score_bits)
                == other
                    .exception_satisfied_threshold
                    .map(canonical_score_bits)
            && self.diff_triggered_threshold.map(canonical_score_bits)
                == other.diff_triggered_threshold.map(canonical_score_bits)
            && self.evidence_sufficient_threshold.map(canonical_score_bits)
                == other
                    .evidence_sufficient_threshold
                    .map(canonical_score_bits)
    }
}

impl Eq for CaseloadVetting {}

impl CaseloadVetting {
    /// Constructs a [`CaseloadVetting`] from per-case `cases`, canonicalizing any slice-scoped
    /// `contested_exhibits` and deriving `vetted_cases` and `contested_cases` in deterministic lexicographical order.
    pub fn from_cases(mut cases: BTreeMap<String, CanonVettingAssessment>) -> Self {
        let mut vetted_cases = Vec::new();
        let mut contested_cases = Vec::new();
        for (canon_ref, assessment) in &mut cases {
            match assessment.vetting_status {
                VettingStatus::Vetted => {
                    assessment.contested_exhibits.clear();
                    assessment.contested_spans.clear();
                    vetted_cases.push(canon_ref.clone());
                }
                VettingStatus::Contested => {
                    assessment.contested_exhibits.sort();
                    assessment.contested_exhibits.dedup();
                    canonicalize_contested_spans(&mut assessment.contested_spans);
                    contested_cases.push(canon_ref.clone());
                }
            }
        }
        Self {
            cases,
            vetted_cases,
            contested_cases,
            threshold: None,
            exception_threshold: None,
            construct_present_threshold: None,
            exception_satisfied_threshold: None,
            diff_triggered_threshold: None,
            evidence_sufficient_threshold: None,
        }
    }

    /// Attaches the effective direct-compliance threshold applied during `vet`.
    ///
    /// `threshold` must be a finite number in `[0.0, 1.0]` (`-0.0` is normalized to `0.0`).
    pub fn with_threshold(mut self, threshold: f64) -> Self {
        self.threshold = Some(if threshold == 0.0 { 0.0 } else { threshold });
        self
    }

    /// Attaches the effective discriminative exception-claim escalation threshold applied during `vet`.
    ///
    /// `exception_threshold` must be a finite number in `[0.0, 1.0]` (`-0.0` is normalized to `0.0`).
    pub fn with_exception_threshold(mut self, exception_threshold: f64) -> Self {
        self.exception_threshold = Some(if exception_threshold == 0.0 {
            0.0
        } else {
            exception_threshold
        });
        self
    }

    /// Attaches the effective governed-construct absence clearance threshold applied during `vet`.
    ///
    /// `construct_present_threshold` must be a finite number in `[0.0, 1.0]` (`-0.0` is normalized to `0.0`).
    pub fn with_construct_present_threshold(mut self, construct_present_threshold: f64) -> Self {
        self.construct_present_threshold = Some(if construct_present_threshold == 0.0 {
            0.0
        } else {
            construct_present_threshold
        });
        self
    }

    /// Attaches the effective statute-aware exception-satisfaction clearance threshold applied during `vet`.
    ///
    /// `exception_satisfied_threshold` must be a finite number in `[0.0, 1.0]` (`-0.0` is normalized to `0.0`).
    pub fn with_exception_satisfied_threshold(
        mut self,
        exception_satisfied_threshold: f64,
    ) -> Self {
        self.exception_satisfied_threshold = Some(if exception_satisfied_threshold == 0.0 {
            0.0
        } else {
            exception_satisfied_threshold
        });
        self
    }

    /// Attaches the effective diff-unaffected clearance threshold applied during `vet`.
    ///
    /// `diff_triggered_threshold` must be a finite number in `[0.0, 1.0]` (`-0.0` is normalized to `0.0`).
    pub fn with_diff_triggered_threshold(mut self, diff_triggered_threshold: f64) -> Self {
        self.diff_triggered_threshold = Some(if diff_triggered_threshold == 0.0 {
            0.0
        } else {
            diff_triggered_threshold
        });
        self
    }

    /// Attaches the effective context-enriched re-vet promotion threshold applied during `vet`.
    ///
    /// `evidence_sufficient_threshold` must be a finite number in `[0.0, 1.0]` (`-0.0` is normalized to `0.0`).
    pub fn with_evidence_sufficient_threshold(
        mut self,
        evidence_sufficient_threshold: f64,
    ) -> Self {
        self.evidence_sufficient_threshold = Some(if evidence_sufficient_threshold == 0.0 {
            0.0
        } else {
            evidence_sufficient_threshold
        });
        self
    }

    /// Returns `true` when zero active cases are contested (`contested_cases.is_empty()`).
    pub fn is_all_vetted(&self) -> bool {
        self.contested_cases.is_empty()
    }

    /// Returns the count of active cases marked [`VettingStatus::Vetted`].
    pub fn vetted_count(&self) -> usize {
        self.cases
            .values()
            .filter(|a| a.vetting_status == VettingStatus::Vetted)
            .count()
    }

    /// Returns the count of active cases marked [`VettingStatus::Contested`].
    pub fn contested_count(&self) -> usize {
        self.cases
            .values()
            .filter(|a| a.vetting_status == VettingStatus::Contested)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caseload::Caseload;

    mod serialization_and_determinism {
        use super::*;

        fn make_basic_assessment(
            summary: &str,
            score: f64,
            status: VettingStatus,
            exhibits: Vec<String>,
            spans: Vec<ContestedSpan>,
        ) -> CanonVettingAssessment {
            CanonVettingAssessment {
                vetting_summary: summary.to_string(),
                vetting_score: score,
                exception_claim_score: None,
                construct_present_score: None,
                exception_satisfied_score: None,
                diff_triggered_score: None,
                evidence_sufficient_score: None,
                revet_outcome: None,
                vetting_status: status,
                exhibit_scores: BTreeMap::new(),
                contested_exhibits: exhibits,
                contested_spans: spans,
            }
        }

        #[test]
        fn test_caseload_vetting_round_trip_and_lexicographical_partitioning() {
            let mut cases = BTreeMap::new();
            cases.insert(
                ".canons/z-rule.md".to_string(),
                CanonVettingAssessment {
                    vetting_summary: "Compliant via discriminative vetting (`jev`: 0.940 >= 0.80)."
                        .to_string(),
                    vetting_score: 0.94,
                    exception_claim_score: Some(0.08),
                    construct_present_score: None,
                    exception_satisfied_score: None,
                    diff_triggered_score: None,
                    evidence_sufficient_score: None,
                    revet_outcome: None,
                    vetting_status: VettingStatus::Vetted,
                    exhibit_scores: BTreeMap::new(),
                    contested_exhibits: Vec::new(),
                    contested_spans: Vec::new(),
                },
            );
            cases.insert(
                ".canons/m-rule.md".to_string(),
                CanonVettingAssessment {
                    vetting_summary:
                        "Contested via discriminative vetting (`jev`: 0.420 < 0.80); requires audit."
                            .to_string(),
                    vetting_score: 0.42,
                    exception_claim_score: Some(0.12),
                    construct_present_score: None,
                    exception_satisfied_score: None,
                    diff_triggered_score: None,
                    evidence_sufficient_score: None,
                    revet_outcome: None,
                    vetting_status: VettingStatus::Contested,
                    exhibit_scores: BTreeMap::new(),
                    contested_exhibits: Vec::new(),
                    contested_spans: Vec::new(),
                },
            );
            cases.insert(
                ".canons/a-rule.md".to_string(),
                CanonVettingAssessment {
                    vetting_summary: "All flags follow kebab-case.".to_string(),
                    vetting_score: 0.98,
                    exception_claim_score: None,
                    construct_present_score: None,
                    exception_satisfied_score: None,
                    diff_triggered_score: None,
                    evidence_sufficient_score: None,
                    revet_outcome: None,
                    vetting_status: VettingStatus::Vetted,
                    exhibit_scores: BTreeMap::new(),
                    contested_exhibits: Vec::new(),
                    contested_spans: Vec::new(),
                },
            );

            let vetting = CaseloadVetting::from_cases(cases);
            assert!(!vetting.is_all_vetted());
            assert_eq!(vetting.vetted_count(), 2);
            assert_eq!(vetting.contested_count(), 1);
            assert_eq!(
                vetting.vetted_cases,
                vec![
                    ".canons/a-rule.md".to_string(),
                    ".canons/z-rule.md".to_string()
                ]
            );
            assert_eq!(
                vetting.contested_cases,
                vec![".canons/m-rule.md".to_string()]
            );
            assert_eq!(VettingStatus::Vetted.as_str(), "vetted");
            assert_eq!(VettingStatus::Contested.as_str(), "contested");

            let caseload = Caseload::new().with_vetting(vetting);
            let encoded = serde_json::to_string(&caseload).expect("serialize vetting caseload");

            let a_pos = encoded.find(".canons/a-rule.md").expect("a-rule");
            let m_pos = encoded.find(".canons/m-rule.md").expect("m-rule");
            let z_pos = encoded.find(".canons/z-rule.md").expect("z-rule");
            assert!(a_pos < m_pos && m_pos < z_pos);

            let summary_pos = encoded.find("\"vetting_summary\"").expect("summary");
            let score_pos = encoded.find("\"vetting_score\"").expect("score");
            let status_pos = encoded.find("\"vetting_status\"").expect("status");
            assert!(summary_pos < score_pos && score_pos < status_pos);

            let decoded: Caseload =
                serde_json::from_str(&encoded).expect("deserialize vetting caseload");
            assert_eq!(decoded, caseload);
            assert_eq!(
                serde_json::to_string(&decoded).expect("re-serialize"),
                encoded
            );
        }

        #[test]
        fn test_unsorted_lists_and_negative_zero_normalize_deterministically() {
            let raw = r#"{
                "cases": {},
                "vetted_cases": [".canons/z.md", ".canons/a.md", ".canons/z.md"],
                "contested_cases": [".canons/y.md", ".canons/b.md"]
            }"#;
            let decoded: CaseloadVetting = serde_json::from_str(raw).expect("decode vetting");
            assert_eq!(
                decoded.vetted_cases,
                vec![".canons/a.md".to_string(), ".canons/z.md".to_string()]
            );
            assert_eq!(
                decoded.contested_cases,
                vec![".canons/b.md".to_string(), ".canons/y.md".to_string()]
            );

            let neg_zero = CanonVettingAssessment {
                vetting_summary: "Contested.".to_string(),
                vetting_score: -0.0,
                exception_claim_score: None,
                construct_present_score: None,
                exception_satisfied_score: None,
                diff_triggered_score: None,
                evidence_sufficient_score: None,
                revet_outcome: None,
                vetting_status: VettingStatus::Contested,
                exhibit_scores: BTreeMap::new(),
                contested_exhibits: Vec::new(),
                contested_spans: Vec::new(),
            };
            let pos_zero = CanonVettingAssessment {
                vetting_summary: "Contested.".to_string(),
                vetting_score: 0.0,
                exception_claim_score: None,
                construct_present_score: None,
                exception_satisfied_score: None,
                diff_triggered_score: None,
                evidence_sufficient_score: None,
                revet_outcome: None,
                vetting_status: VettingStatus::Contested,
                exhibit_scores: BTreeMap::new(),
                contested_exhibits: Vec::new(),
                contested_spans: Vec::new(),
            };
            assert_eq!(neg_zero, pos_zero);
            let json = serde_json::to_string(&neg_zero).expect("serialize -0.0");
            assert!(!json.contains("-0.0"));
            assert!(json.contains("\"vetting_score\":0.0"));
            assert!(!json.contains("exception_claim_score"));
            assert!(!json.contains("contested_exhibits"));
            assert!(!json.contains("contested_spans"));
        }

        #[test]
        fn test_contested_exhibits_omits_when_vetted_and_canonicalizes_partial_slice_paths() {
            let mut cases = BTreeMap::new();
            cases.insert(
                ".canons/vetted.md".to_string(),
                make_basic_assessment(
                    "All slices cleared.",
                    0.91,
                    VettingStatus::Vetted,
                    vec!["src/should_be_cleared.rs".to_string()],
                    vec![ContestedSpan {
                        path: "src/should_be_cleared.rs".to_string(),
                        start_line: 10,
                        end_line: 55,
                        score: 0.2,
                    }],
                ),
            );
            cases.insert(
                ".canons/partial.md".to_string(),
                make_basic_assessment(
                    "1 of 3 slices contested.",
                    0.34,
                    VettingStatus::Contested,
                    vec![
                        "src/z_mod.rs".to_string(),
                        "src/a_mod.rs".to_string(),
                        "src/z_mod.rs".to_string(),
                    ],
                    vec![
                        ContestedSpan {
                            path: "src/z_mod.rs".to_string(),
                            start_line: 90,
                            end_line: 140,
                            score: 0.34,
                        },
                        ContestedSpan {
                            path: "src/a_mod.rs".to_string(),
                            start_line: 0,
                            end_line: 0,
                            score: -0.0,
                        },
                        ContestedSpan {
                            path: "src/z_mod.rs".to_string(),
                            start_line: 90,
                            end_line: 140,
                            score: 0.18,
                        },
                    ],
                ),
            );

            let vetting = CaseloadVetting::from_cases(cases);
            assert!(
                vetting.cases[".canons/vetted.md"]
                    .contested_exhibits
                    .is_empty()
            );
            assert!(
                vetting.cases[".canons/vetted.md"]
                    .contested_spans
                    .is_empty()
            );
            assert_eq!(
                vetting.cases[".canons/partial.md"].contested_exhibits,
                vec!["src/a_mod.rs".to_string(), "src/z_mod.rs".to_string()]
            );
            assert_eq!(
                vetting.cases[".canons/partial.md"].contested_spans,
                vec![
                    ContestedSpan {
                        path: "src/a_mod.rs".to_string(),
                        start_line: 1,
                        end_line: 1,
                        score: 0.0,
                    },
                    ContestedSpan {
                        path: "src/z_mod.rs".to_string(),
                        start_line: 90,
                        end_line: 140,
                        score: 0.18,
                    },
                ]
            );

            let encoded = serde_json::to_string(&vetting).expect("serialize partial vetting");
            assert_eq!(encoded.matches("\"contested_exhibits\"").count(), 1);
            assert_eq!(encoded.matches("\"contested_spans\"").count(), 1);
            assert!(encoded.contains(r#""contested_exhibits":["src/a_mod.rs","src/z_mod.rs"]"#));

            let decoded: CaseloadVetting =
                serde_json::from_str(&encoded).expect("round-trip partial vetting");
            assert_eq!(decoded, vetting);
        }

        #[test]
        fn test_vetting_thresholds_round_trip_legacy_fallback_and_validation() {
            let vetting = CaseloadVetting::default()
                .with_threshold(0.70)
                .with_exception_threshold(0.45)
                .with_construct_present_threshold(0.20)
                .with_exception_satisfied_threshold(0.90);
            let encoded = serde_json::to_string(&vetting).expect("serialize thresholds");
            assert!(encoded.contains(r#""threshold":0.7"#));
            assert!(encoded.contains(r#""exception_threshold":0.45"#));
            assert!(encoded.contains(r#""construct_present_threshold":0.2"#));
            assert!(encoded.contains(r#""exception_satisfied_threshold":0.9"#));

            let decoded: CaseloadVetting =
                serde_json::from_str(&encoded).expect("deserialize thresholds");
            assert_eq!(decoded, vetting);

            // Legacy JSON omitting threshold and new score fields deserializes with None.
            let legacy: CaseloadVetting = serde_json::from_str(
                r#"{
                    "cases": {
                        ".canons/legacy.md": {
                            "vetting_summary": "Legacy vetted.",
                            "vetting_score": 0.92,
                            "vetting_status": "vetted"
                        }
                    },
                    "vetted_cases": [".canons/legacy.md"],
                    "contested_cases": []
                }"#,
            )
            .expect("deserialize legacy vetting");
            assert_eq!(legacy.threshold, None);
            assert_eq!(legacy.exception_threshold, None);
            assert_eq!(legacy.construct_present_threshold, None);
            assert_eq!(legacy.exception_satisfied_threshold, None);
            let legacy_case = &legacy.cases[".canons/legacy.md"];
            assert_eq!(legacy_case.construct_present_score, None);
            assert_eq!(legacy_case.exception_satisfied_score, None);
            assert!(legacy_case.exhibit_scores.is_empty());

            // Out-of-bounds thresholds are rejected on deserialization.
            for bad in [
                r#"{"threshold":1.2}"#,
                r#"{"exception_threshold":-0.1}"#,
                r#"{"construct_present_threshold":1.5}"#,
                r#"{"exception_satisfied_threshold":-0.2}"#,
            ] {
                assert!(serde_json::from_str::<CaseloadVetting>(bad).is_err());
            }
        }

        #[test]
        fn test_exhibit_vetting_scores_round_trip_and_bounds() {
            let mut exhibit_scores = BTreeMap::new();
            exhibit_scores.insert(
                "src/z.rs".to_string(),
                ExhibitVettingScores {
                    vetting_score: -0.0,
                    exception_claim_score: Some(0.12),
                    construct_present_score: Some(0.88),
                    exception_satisfied_score: None,
                    diff_triggered_score: None,
                },
            );
            exhibit_scores.insert(
                "src/a.rs".to_string(),
                ExhibitVettingScores {
                    vetting_score: 0.94,
                    exception_claim_score: Some(0.03),
                    construct_present_score: Some(0.05),
                    exception_satisfied_score: Some(0.97),
                    diff_triggered_score: None,
                },
            );
            let with_exhibits = CanonVettingAssessment {
                vetting_summary: "Mixed.".to_string(),
                vetting_score: 0.0,
                exception_claim_score: Some(0.12),
                construct_present_score: Some(0.88),
                exception_satisfied_score: Some(0.97),
                diff_triggered_score: None,
                evidence_sufficient_score: None,
                revet_outcome: None,
                vetting_status: VettingStatus::Contested,
                exhibit_scores,
                contested_exhibits: vec!["src/z.rs".to_string()],
                contested_spans: Vec::new(),
            };
            let encoded_ex = serde_json::to_string(&with_exhibits).expect("serialize exhibits");
            assert!(!encoded_ex.contains("-0.0"));
            assert!(encoded_ex.find("src/a.rs").unwrap() < encoded_ex.find("src/z.rs").unwrap());
            let decoded_ex: CanonVettingAssessment =
                serde_json::from_str(&encoded_ex).expect("deserialize exhibits");
            assert_eq!(decoded_ex, with_exhibits);
            assert!(
                serde_json::from_str::<ExhibitVettingScores>(r#"{"vetting_score":1.5}"#).is_err()
            );
        }

        #[test]
        fn test_folded_compliance_score_reflects_clearing_signal() {
            let direct = CanonVettingAssessment {
                vetting_summary: "Direct.".to_string(),
                vetting_score: 0.92,
                exception_claim_score: Some(0.05),
                construct_present_score: Some(0.85),
                exception_satisfied_score: None,
                diff_triggered_score: None,
                evidence_sufficient_score: None,
                revet_outcome: None,
                vetting_status: VettingStatus::Vetted,
                exhibit_scores: BTreeMap::new(),
                contested_exhibits: Vec::new(),
                contested_spans: Vec::new(),
            };
            assert!((direct.folded_compliance_score() - 0.92).abs() < 1e-9);

            let absent_cleared = CanonVettingAssessment {
                vetting_summary: "Construct absent.".to_string(),
                vetting_score: 0.103,
                exception_claim_score: Some(0.787),
                construct_present_score: Some(0.08),
                exception_satisfied_score: None,
                diff_triggered_score: None,
                evidence_sufficient_score: None,
                revet_outcome: None,
                vetting_status: VettingStatus::Vetted,
                exhibit_scores: BTreeMap::new(),
                contested_exhibits: Vec::new(),
                contested_spans: Vec::new(),
            };
            assert!((absent_cleared.folded_compliance_score() - 0.92).abs() < 1e-9);

            let exception_cleared = CanonVettingAssessment {
                vetting_summary: "Exception #1 satisfied.".to_string(),
                vetting_score: 0.25,
                exception_claim_score: Some(0.90),
                construct_present_score: Some(0.90),
                exception_satisfied_score: Some(0.96),
                diff_triggered_score: None,
                evidence_sufficient_score: None,
                revet_outcome: None,
                vetting_status: VettingStatus::Vetted,
                exhibit_scores: BTreeMap::new(),
                contested_exhibits: Vec::new(),
                contested_spans: Vec::new(),
            };
            assert!((exception_cleared.folded_compliance_score() - 0.96).abs() < 1e-9);

            let diff_unaffected = CanonVettingAssessment {
                vetting_summary: "Diff unaffected.".to_string(),
                vetting_score: 0.22,
                exception_claim_score: Some(0.05),
                construct_present_score: Some(0.90),
                exception_satisfied_score: None,
                diff_triggered_score: Some(0.06),
                evidence_sufficient_score: Some(0.92),
                revet_outcome: None,
                vetting_status: VettingStatus::Vetted,
                exhibit_scores: BTreeMap::new(),
                contested_exhibits: Vec::new(),
                contested_spans: Vec::new(),
            };
            assert!((diff_unaffected.folded_compliance_score() - 0.94).abs() < 1e-9);
        }

        #[test]
        fn test_folded_compliance_score_folds_per_exhibit_mixed_paths() {
            let mixed_diff_and_direct = CanonVettingAssessment {
                vetting_summary: "Mixed paths.".to_string(),
                vetting_score: 0.476,
                exception_claim_score: Some(0.011),
                construct_present_score: Some(0.971),
                exception_satisfied_score: None,
                diff_triggered_score: Some(0.888),
                evidence_sufficient_score: Some(0.901),
                revet_outcome: None,
                vetting_status: VettingStatus::Vetted,
                exhibit_scores: BTreeMap::from([
                    (
                        "src/renamed.rs".to_string(),
                        ExhibitVettingScores {
                            vetting_score: 0.476,
                            exception_claim_score: Some(0.011),
                            construct_present_score: Some(0.95),
                            exception_satisfied_score: None,
                            diff_triggered_score: Some(0.038),
                        },
                    ),
                    (
                        "src/edited.rs".to_string(),
                        ExhibitVettingScores {
                            vetting_score: 0.92,
                            exception_claim_score: Some(0.01),
                            construct_present_score: Some(0.971),
                            exception_satisfied_score: None,
                            diff_triggered_score: Some(0.888),
                        },
                    ),
                ]),
                contested_exhibits: Vec::new(),
                contested_spans: Vec::new(),
            };
            // min(max(0.476, 1 - 0.95, 1 - 0.038), max(0.92, 1 - 0.971, 1 - 0.888)) = min(0.962, 0.92) = 0.92
            assert!((mixed_diff_and_direct.folded_compliance_score() - 0.92).abs() < 1e-9);

            let mixed_absent_and_exception = CanonVettingAssessment {
                vetting_summary: "Mixed absent + exception.".to_string(),
                vetting_score: 0.15,
                exception_claim_score: Some(0.85),
                construct_present_score: Some(0.92),
                exception_satisfied_score: Some(0.10),
                diff_triggered_score: None,
                evidence_sufficient_score: Some(0.95),
                revet_outcome: None,
                vetting_status: VettingStatus::Vetted,
                exhibit_scores: BTreeMap::from([
                    (
                        "src/absent.rs".to_string(),
                        ExhibitVettingScores {
                            vetting_score: 0.15,
                            exception_claim_score: Some(0.05),
                            construct_present_score: Some(0.08),
                            exception_satisfied_score: Some(0.10),
                            diff_triggered_score: None,
                        },
                    ),
                    (
                        "src/excused.rs".to_string(),
                        ExhibitVettingScores {
                            vetting_score: 0.25,
                            exception_claim_score: Some(0.85),
                            construct_present_score: Some(0.92),
                            exception_satisfied_score: Some(0.96),
                            diff_triggered_score: None,
                        },
                    ),
                ]),
                contested_exhibits: Vec::new(),
                contested_spans: Vec::new(),
            };
            // min(1 - 0.08, 0.96) = 0.92
            assert!((mixed_absent_and_exception.folded_compliance_score() - 0.92).abs() < 1e-9);
        }

        #[test]
        fn test_revet_outcome_and_gate_fields_round_trip_and_bounds() {
            let vetting = CaseloadVetting::from_cases(BTreeMap::from([(
                ".canons/diff-rule.md".to_string(),
                CanonVettingAssessment {
                    vetting_summary: "Cleared in enriched re-vet.".to_string(),
                    vetting_score: 0.91,
                    exception_claim_score: Some(0.04),
                    construct_present_score: Some(0.88),
                    exception_satisfied_score: None,
                    diff_triggered_score: Some(0.11),
                    evidence_sufficient_score: Some(0.28),
                    revet_outcome: Some(VettingRevetOutcome::Cleared),
                    vetting_status: VettingStatus::Vetted,
                    exhibit_scores: BTreeMap::from([(
                        "src/app.rs".to_string(),
                        ExhibitVettingScores {
                            vetting_score: 0.91,
                            exception_claim_score: Some(0.04),
                            construct_present_score: Some(0.88),
                            exception_satisfied_score: None,
                            diff_triggered_score: Some(0.11),
                        },
                    )]),
                    contested_exhibits: Vec::new(),
                    contested_spans: Vec::new(),
                },
            )]))
            .with_diff_triggered_threshold(0.20)
            .with_evidence_sufficient_threshold(0.50);

            let encoded = serde_json::to_string(&vetting).expect("serialize revet vetting");
            assert!(encoded.contains(r#""revet_outcome":"cleared""#));
            assert!(encoded.contains(r#""diff_triggered_score":0.11"#));
            assert!(encoded.contains(r#""evidence_sufficient_score":0.28"#));
            assert!(encoded.contains(r#""diff_triggered_threshold":0.2"#));
            assert!(encoded.contains(r#""evidence_sufficient_threshold":0.5"#));

            let decoded: CaseloadVetting =
                serde_json::from_str(&encoded).expect("deserialize revet vetting");
            assert_eq!(decoded, vetting);
            assert_eq!(VettingRevetOutcome::Cleared.as_str(), "cleared");
            assert_eq!(
                VettingRevetOutcome::RemainedContested.as_str(),
                "remained_contested"
            );
            assert_eq!(
                VettingRevetOutcome::SkippedBudgetExceeded.as_str(),
                "skipped_budget_exceeded"
            );

            for bad in [
                r#"{"diff_triggered_threshold":1.2}"#,
                r#"{"evidence_sufficient_threshold":-0.1}"#,
            ] {
                assert!(serde_json::from_str::<CaseloadVetting>(bad).is_err());
            }
        }
    }

    mod score_bounds_and_status {
        use super::*;

        #[test]
        fn test_rejects_non_finite_and_out_of_bounds_scores() {
            assert!(normalize_vetting_score(f64::NAN).is_err());
            assert!(normalize_vetting_score(f64::INFINITY).is_err());
            assert!(normalize_vetting_score(-0.01).is_err());
            assert!(normalize_vetting_score(1.01).is_err());
            assert_eq!(VettingStatus::from_score(0.80, 0.80), VettingStatus::Vetted);
            assert_eq!(
                VettingStatus::from_score(0.799, 0.80),
                VettingStatus::Contested
            );
        }
    }
}
