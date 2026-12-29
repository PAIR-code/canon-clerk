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

/// Prima facie merits compliance vetting assessment for a single retained case (`docs/architecture/nodes/vet.md` §3).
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
    /// Optional discriminative initial-vetting evidence-sufficiency score in `[0.0, 1.0]`
    /// (conjunctive min across initial slices); omitted on oversized fail-safe contests.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub evidence_sufficient_score: Option<f64>,
    /// Optional selective context-enriched re-vetting outcome; emitted strictly when
    /// context-enriched re-vetting was triggered for this case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revet_outcome: Option<VettingRevetOutcome>,
    /// Deterministically derived prima facie compliance status (`"vetted"` or `"contested"`).
    pub vetting_status: VettingStatus,
    /// Deterministic per-file discriminative vetting scores keyed by retained file exhibit path;
    /// omitted when empty (metadata-only cases or oversized fail-safe contests).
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

impl CanonVettingAssessment {
    /// Returns the effective compliance score in `[0.0, 1.0]` for carrying a vetted case forward
    /// into downstream `audit` verdicts.
    pub fn folded_compliance_score(&self) -> f64 {
        if self.vetting_score == 0.0 {
            0.0
        } else {
            self.vetting_score
        }
    }
}

impl PartialEq for CanonVettingAssessment {
    fn eq(&self, other: &Self) -> bool {
        self.vetting_summary == other.vetting_summary
            && canonical_score_bits(self.vetting_score) == canonical_score_bits(other.vetting_score)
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

/// Prima facie merits compliance vetting assessments and case partition captured during `vet` (`docs/architecture/nodes/vet.md` §3).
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
                make_basic_assessment(
                    "Compliant via discriminative vetting (`jev`: 0.940 >= 0.80).",
                    0.94,
                    VettingStatus::Vetted,
                    Vec::new(),
                    Vec::new(),
                ),
            );
            cases.insert(
                ".canons/m-rule.md".to_string(),
                make_basic_assessment(
                    "Contested via discriminative vetting (`jev`: 0.420 < 0.80); requires audit.",
                    0.42,
                    VettingStatus::Contested,
                    Vec::new(),
                    Vec::new(),
                ),
            );
            cases.insert(
                ".canons/a-rule.md".to_string(),
                make_basic_assessment(
                    "All flags follow kebab-case.",
                    0.98,
                    VettingStatus::Vetted,
                    Vec::new(),
                    Vec::new(),
                ),
            );

            let vetting = CaseloadVetting::from_cases(cases)
                .with_threshold(0.80)
                .with_evidence_sufficient_threshold(0.75);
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

            let caseload = Caseload::new().with_vetting(vetting);
            let encoded = serde_json::to_string(&caseload).expect("serialize vetting caseload");
            let decoded: Caseload =
                serde_json::from_str(&encoded).expect("deserialize vetting caseload");
            assert_eq!(decoded, caseload);
            assert_eq!(
                serde_json::to_string(&decoded).expect("re-serialize"),
                encoded
            );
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
                vetting.cases[".canons/partial.md"].contested_spans[0].start_line,
                1
            );
        }
    }
}
