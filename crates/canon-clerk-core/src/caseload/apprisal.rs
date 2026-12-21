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

//! Data plane models for the `.apprisal` namespace (`docs/architecture/nodes/apprise.md` §3).

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;

/// Deterministically derived statutory apprisal status (`docs/architecture/nodes/apprise.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ApprisalStatus {
    /// Canon claims prospective subject-matter jurisdiction (`apprisal_score >= threshold`).
    Applicable,
    /// Canon does not govern the prospective design intent and target scope (`apprisal_score < threshold`).
    Dismissed,
}

impl ApprisalStatus {
    /// Returns the canonical wire representation (`"applicable"` or `"dismissed"`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Applicable => "applicable",
            Self::Dismissed => "dismissed",
        }
    }

    /// Derives [`ApprisalStatus`] deterministically from `score` against `threshold`.
    pub fn from_score(score: f64, threshold: f64) -> Self {
        if score >= threshold {
            Self::Applicable
        } else {
            Self::Dismissed
        }
    }
}

/// Deterministically derived Pass-2 salience classification for an applicable canon (`docs/architecture/nodes/apprise.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SalienceStatus {
    /// Applicable canon surfaced for generative `advise` synthesis.
    Salient,
    /// Applicable universal ambient-hygiene canon suppressed deterministically upstream of `advise`.
    Baseline,
}

impl SalienceStatus {
    /// Returns the canonical wire representation (`"salient"` or `"baseline"`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Salient => "salient",
            Self::Baseline => "baseline",
        }
    }
}

/// Named Pass-2 tripartite salience scores in `[0.0, 1.0]` for an applicable canon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SalienceScores {
    /// Probability in `[0.0, 1.0]` that the intent as stated directly contradicts this canon.
    pub direct_conflict: f64,
    /// Probability in `[0.0, 1.0]` that carrying out the intent as written omits a required artifact or safeguard.
    pub latent_omission: f64,
    /// Probability in `[0.0, 1.0]` that this canon imposes a substantive upfront design constraint on the proposal.
    pub design_constraint: f64,
}

/// Named Pass-2 tripartite salience thresholds in `[0.0, 1.0]` applied during `apprise`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SalienceThresholds {
    /// Minimum `direct_conflict` score in `[0.0, 1.0]` that classifies an applicable canon as `"salient"`.
    pub direct_conflict: f64,
    /// Minimum `latent_omission` score in `[0.0, 1.0]` that classifies an applicable canon as `"salient"`.
    pub latent_omission: f64,
    /// Minimum `design_constraint` score in `[0.0, 1.0]` that classifies an applicable canon as `"salient"`.
    pub design_constraint: f64,
}

/// Validates that a heuristic score is finite and within `[0.0, 1.0]`, normalizing `-0.0` to `0.0`.
pub fn normalize_unit_score(score: f64) -> Result<f64, String> {
    if !score.is_finite() {
        return Err("apprisal_score must be a finite number in [0.0, 1.0]".to_string());
    }
    if !(0.0..=1.0).contains(&score) {
        return Err(format!(
            "apprisal_score must be within [0.0, 1.0], got {score}"
        ));
    }
    Ok(if score == 0.0 { 0.0 } else { score })
}

fn serialize_unit_score<S>(score: &f64, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    let normalized = normalize_unit_score(*score).map_err(serde::ser::Error::custom)?;
    serializer.serialize_f64(normalized)
}

fn deserialize_unit_score<'de, D>(deserializer: D) -> Result<f64, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = f64::deserialize(deserializer)?;
    normalize_unit_score(raw).map_err(serde::de::Error::custom)
}

fn serialize_optional_unit_score<S>(score: &Option<f64>, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    match score {
        Some(value) => {
            let normalized = normalize_unit_score(*value).map_err(serde::ser::Error::custom)?;
            serializer.serialize_some(&normalized)
        }
        None => serializer.serialize_none(),
    }
}

fn deserialize_optional_unit_score<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Option::<f64>::deserialize(deserializer)?;
    raw.map(normalize_unit_score)
        .transpose()
        .map_err(serde::de::Error::custom)
}

fn canonical_score_bits(score: f64) -> u64 {
    if score == 0.0 {
        0.0_f64.to_bits()
    } else {
        score.to_bits()
    }
}

/// Prospective statutory jurisdiction assessment for a single candidate canon (`docs/architecture/nodes/apprise.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct CanonApprisalAssessment {
    /// Rationale explaining why the canon does or does not govern the prospective design intent and target scope.
    pub apprisal_summary: String,
    /// Continuous prospective applicability score in `[0.0, 1.0]`.
    #[serde(
        serialize_with = "serialize_unit_score",
        deserialize_with = "deserialize_unit_score"
    )]
    pub apprisal_score: f64,
    /// Deterministically derived statutory apprisal status (`"applicable"` or `"dismissed"`).
    pub apprisal_status: ApprisalStatus,
    /// Optional Pass-2 salience status (`"salient"` or `"baseline"`), populated for `"applicable"` canons after Pass 2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub salience_status: Option<SalienceStatus>,
    /// Optional Pass-2 `direct_conflict` score in `[0.0, 1.0]`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_unit_score",
        deserialize_with = "deserialize_optional_unit_score"
    )]
    pub direct_conflict_score: Option<f64>,
    /// Optional Pass-2 `latent_omission` score in `[0.0, 1.0]`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_unit_score",
        deserialize_with = "deserialize_optional_unit_score"
    )]
    pub latent_omission_score: Option<f64>,
    /// Optional Pass-2 `design_constraint` score in `[0.0, 1.0]`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_unit_score",
        deserialize_with = "deserialize_optional_unit_score"
    )]
    pub design_constraint_score: Option<f64>,
}

impl CanonApprisalAssessment {
    /// Constructs a Pass-1-only assessment (no Pass-2 salience fields populated).
    pub fn new(
        apprisal_summary: impl Into<String>,
        apprisal_score: f64,
        apprisal_status: ApprisalStatus,
    ) -> Self {
        Self {
            apprisal_summary: apprisal_summary.into(),
            apprisal_score,
            apprisal_status,
            salience_status: None,
            direct_conflict_score: None,
            latent_omission_score: None,
            design_constraint_score: None,
        }
    }

    /// Attaches Pass-2 tripartite salience classification and scores.
    ///
    /// Every field on `scores` must be a finite number in `[0.0, 1.0]` (`-0.0` is normalized to `0.0`).
    pub fn with_salience(
        mut self,
        salience_status: SalienceStatus,
        scores: SalienceScores,
    ) -> Self {
        self.salience_status = Some(salience_status);
        self.direct_conflict_score = Some(if scores.direct_conflict == 0.0 {
            0.0
        } else {
            scores.direct_conflict
        });
        self.latent_omission_score = Some(if scores.latent_omission == 0.0 {
            0.0
        } else {
            scores.latent_omission
        });
        self.design_constraint_score = Some(if scores.design_constraint == 0.0 {
            0.0
        } else {
            scores.design_constraint
        });
        self
    }
}

impl PartialEq for CanonApprisalAssessment {
    fn eq(&self, other: &Self) -> bool {
        self.apprisal_summary == other.apprisal_summary
            && canonical_score_bits(self.apprisal_score)
                == canonical_score_bits(other.apprisal_score)
            && self.apprisal_status == other.apprisal_status
            && self.salience_status == other.salience_status
            && self.direct_conflict_score.map(canonical_score_bits)
                == other.direct_conflict_score.map(canonical_score_bits)
            && self.latent_omission_score.map(canonical_score_bits)
                == other.latent_omission_score.map(canonical_score_bits)
            && self.design_constraint_score.map(canonical_score_bits)
                == other.design_constraint_score.map(canonical_score_bits)
    }
}

impl Eq for CanonApprisalAssessment {}

/// Prospective statutory notice assessments captured during the `apprise` stage (`docs/architecture/nodes/apprise.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct CaseloadApprisal {
    /// Deterministic per-canon apprisal assessments keyed by candidate canon identifier.
    #[serde(default)]
    pub assessments: BTreeMap<String, CanonApprisalAssessment>,
    /// Optional effective Pass-1 jurisdiction decision threshold in `[0.0, 1.0]` applied during `apprise`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_unit_score",
        deserialize_with = "deserialize_optional_unit_score"
    )]
    pub apprisal_threshold: Option<f64>,
    /// Optional Pass-2 `direct_conflict` salience threshold in `[0.0, 1.0]`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_unit_score",
        deserialize_with = "deserialize_optional_unit_score"
    )]
    pub direct_conflict_threshold: Option<f64>,
    /// Optional Pass-2 `latent_omission` salience threshold in `[0.0, 1.0]`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_unit_score",
        deserialize_with = "deserialize_optional_unit_score"
    )]
    pub latent_omission_threshold: Option<f64>,
    /// Optional Pass-2 `design_constraint` salience threshold in `[0.0, 1.0]`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_unit_score",
        deserialize_with = "deserialize_optional_unit_score"
    )]
    pub design_constraint_threshold: Option<f64>,
}

impl PartialEq for CaseloadApprisal {
    fn eq(&self, other: &Self) -> bool {
        self.assessments == other.assessments
            && self.apprisal_threshold.map(canonical_score_bits)
                == other.apprisal_threshold.map(canonical_score_bits)
            && self.direct_conflict_threshold.map(canonical_score_bits)
                == other.direct_conflict_threshold.map(canonical_score_bits)
            && self.latent_omission_threshold.map(canonical_score_bits)
                == other.latent_omission_threshold.map(canonical_score_bits)
            && self.design_constraint_threshold.map(canonical_score_bits)
                == other.design_constraint_threshold.map(canonical_score_bits)
    }
}

impl Eq for CaseloadApprisal {}

impl CaseloadApprisal {
    /// Attaches the effective Pass-1 jurisdiction decision threshold applied during `apprise`.
    ///
    /// `threshold` must be a finite number in `[0.0, 1.0]` (`-0.0` is normalized to `0.0`).
    pub fn with_threshold(mut self, threshold: f64) -> Self {
        self.apprisal_threshold = Some(if threshold == 0.0 { 0.0 } else { threshold });
        self
    }

    /// Attaches the effective Pass-2 tripartite salience thresholds applied during `apprise`.
    ///
    /// Every field on `thresholds` must be a finite number in `[0.0, 1.0]` (`-0.0` is normalized to `0.0`).
    pub fn with_salience_thresholds(mut self, thresholds: SalienceThresholds) -> Self {
        self.direct_conflict_threshold = Some(if thresholds.direct_conflict == 0.0 {
            0.0
        } else {
            thresholds.direct_conflict
        });
        self.latent_omission_threshold = Some(if thresholds.latent_omission == 0.0 {
            0.0
        } else {
            thresholds.latent_omission
        });
        self.design_constraint_threshold = Some(if thresholds.design_constraint == 0.0 {
            0.0
        } else {
            thresholds.design_constraint
        });
        self
    }

    /// Returns `true` when Pass-2 salience triage metadata is present on this apprisal, and `false` otherwise.
    pub fn has_salience_triage(&self) -> bool {
        self.direct_conflict_threshold.is_some()
            || self.latent_omission_threshold.is_some()
            || self.design_constraint_threshold.is_some()
            || self
                .assessments
                .values()
                .any(|a| a.salience_status.is_some())
    }

    /// Returns the count of candidate canons marked [`ApprisalStatus::Applicable`].
    pub fn applicable_count(&self) -> usize {
        self.assessments
            .values()
            .filter(|a| a.apprisal_status == ApprisalStatus::Applicable)
            .count()
    }

    /// Returns the count of applicable canons marked [`SalienceStatus::Salient`].
    pub fn salient_count(&self) -> usize {
        self.assessments
            .values()
            .filter(|a| {
                a.apprisal_status == ApprisalStatus::Applicable
                    && a.salience_status == Some(SalienceStatus::Salient)
            })
            .count()
    }

    /// Returns the count of applicable canons marked [`SalienceStatus::Baseline`].
    pub fn baseline_count(&self) -> usize {
        self.assessments
            .values()
            .filter(|a| {
                a.apprisal_status == ApprisalStatus::Applicable
                    && a.salience_status == Some(SalienceStatus::Baseline)
            })
            .count()
    }

    /// Returns the count of candidate canons marked [`ApprisalStatus::Dismissed`].
    pub fn dismissed_count(&self) -> usize {
        self.assessments
            .values()
            .filter(|a| a.apprisal_status == ApprisalStatus::Dismissed)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caseload::Caseload;

    mod serialization_and_determinism {
        use super::*;

        #[test]
        fn test_caseload_apprisal_round_trip_and_lexicographical_key_order() {
            let mut assessments = BTreeMap::new();
            assessments.insert(
                ".canons/z-rule.md".to_string(),
                CanonApprisalAssessment::new(
                    "Unrelated to database migrations.",
                    0.05,
                    ApprisalStatus::Dismissed,
                ),
            );
            assessments.insert(
                ".canons/a-rule.md".to_string(),
                CanonApprisalAssessment::new(
                    "Governs provider cache expiration.",
                    0.92,
                    ApprisalStatus::Applicable,
                ),
            );

            let apprisal = CaseloadApprisal {
                assessments,
                ..CaseloadApprisal::default()
            };
            assert_eq!(apprisal.applicable_count(), 1);
            assert_eq!(apprisal.dismissed_count(), 1);
            assert!(!apprisal.has_salience_triage());
            assert_eq!(ApprisalStatus::Applicable.as_str(), "applicable");
            assert_eq!(ApprisalStatus::Dismissed.as_str(), "dismissed");
            assert_eq!(SalienceStatus::Salient.as_str(), "salient");
            assert_eq!(SalienceStatus::Baseline.as_str(), "baseline");

            let caseload = Caseload::new().with_apprisal(apprisal);
            let encoded = serde_json::to_string(&caseload).expect("serialize apprisal caseload");

            let a_pos = encoded.find(".canons/a-rule.md").expect("a-rule present");
            let z_pos = encoded.find(".canons/z-rule.md").expect("z-rule present");
            assert!(a_pos < z_pos, "assessments must serialize in sorted order");

            let summary_pos = encoded
                .find("\"apprisal_summary\"")
                .expect("summary field present");
            let score_pos = encoded
                .find("\"apprisal_score\"")
                .expect("score field present");
            let status_pos = encoded
                .find("\"apprisal_status\"")
                .expect("status field present");
            assert!(
                summary_pos < score_pos && score_pos < status_pos,
                "reason-first field order preserved in serialized struct"
            );

            let decoded: Caseload =
                serde_json::from_str(&encoded).expect("deserialize apprisal caseload");
            assert_eq!(decoded, caseload);

            let reencoded = serde_json::to_string(&decoded).expect("re-serialize caseload");
            assert_eq!(encoded, reencoded);
        }

        #[test]
        fn test_negative_zero_normalizes_deterministically() {
            let neg_zero = CanonApprisalAssessment::new(
                "Zero applicability.",
                -0.0,
                ApprisalStatus::Dismissed,
            );
            let pos_zero =
                CanonApprisalAssessment::new("Zero applicability.", 0.0, ApprisalStatus::Dismissed);
            assert_eq!(neg_zero, pos_zero);

            let json = serde_json::to_string(&neg_zero).expect("serialize -0.0");
            assert!(json.contains("\"apprisal_score\":0.0"));
            assert!(!json.contains("-0.0"));
        }

        #[test]
        fn test_pass2_salience_fields_round_trip_and_legacy_omission() {
            let mut assessments = BTreeMap::new();
            assessments.insert(
                ".canons/salient.md".to_string(),
                CanonApprisalAssessment::new("Salient canon.", 0.94, ApprisalStatus::Applicable)
                    .with_salience(
                        SalienceStatus::Salient,
                        SalienceScores {
                            direct_conflict: 0.85,
                            latent_omission: 0.70,
                            design_constraint: 0.80,
                        },
                    ),
            );
            assessments.insert(
                ".canons/baseline.md".to_string(),
                CanonApprisalAssessment::new("Baseline canon.", 0.88, ApprisalStatus::Applicable)
                    .with_salience(
                        SalienceStatus::Baseline,
                        SalienceScores {
                            direct_conflict: 0.05,
                            latent_omission: 0.08,
                            design_constraint: 0.04,
                        },
                    ),
            );
            assessments.insert(
                ".canons/dismissed.md".to_string(),
                CanonApprisalAssessment::new("Dismissed canon.", 0.04, ApprisalStatus::Dismissed),
            );

            let apprisal = CaseloadApprisal {
                assessments,
                ..CaseloadApprisal::default()
            }
            .with_threshold(0.5)
            .with_salience_thresholds(SalienceThresholds {
                direct_conflict: 0.5,
                latent_omission: 0.5,
                design_constraint: 0.5,
            });

            assert!(apprisal.has_salience_triage());
            assert_eq!(apprisal.applicable_count(), 2);
            assert_eq!(apprisal.salient_count(), 1);
            assert_eq!(apprisal.baseline_count(), 1);
            assert_eq!(apprisal.dismissed_count(), 1);

            let encoded = serde_json::to_string(&apprisal).expect("serialize salience apprisal");
            let decoded: CaseloadApprisal =
                serde_json::from_str(&encoded).expect("deserialize salience apprisal");
            assert_eq!(decoded, apprisal);

            // Legacy JSON without Pass-2 fields deserializes cleanly.
            let legacy_json = r#"{
                "assessments": {
                    ".canons/legacy.md": {
                        "apprisal_summary": "Legacy.",
                        "apprisal_score": 0.9,
                        "apprisal_status": "applicable"
                    }
                },
                "threshold": 0.5
            }"#;
            let legacy: CaseloadApprisal =
                serde_json::from_str(legacy_json).expect("deserialize legacy apprisal");
            assert!(!legacy.has_salience_triage());
            assert_eq!(legacy.applicable_count(), 1);
            assert_eq!(legacy.salient_count(), 0);
        }
    }

    mod score_validation {
        use super::*;

        #[test]
        fn test_rejects_non_finite_and_out_of_bounds_scores() {
            assert!(normalize_unit_score(f64::NAN).is_err());
            assert!(normalize_unit_score(f64::INFINITY).is_err());
            assert!(normalize_unit_score(f64::NEG_INFINITY).is_err());
            assert!(normalize_unit_score(-0.01).is_err());
            assert!(normalize_unit_score(1.01).is_err());
            assert_eq!(normalize_unit_score(0.0).unwrap(), 0.0);
            assert_eq!(normalize_unit_score(0.5).unwrap(), 0.5);
            assert_eq!(normalize_unit_score(1.0).unwrap(), 1.0);

            let out_of_bounds_json = r#"{
                "apprisal_summary": "Invalid score.",
                "apprisal_score": 1.5,
                "apprisal_status": "applicable"
            }"#;
            let err = serde_json::from_str::<CanonApprisalAssessment>(out_of_bounds_json)
                .expect_err("score > 1.0 must fail deserialization");
            assert!(err.to_string().contains("[0.0, 1.0]"));

            let non_finite =
                CanonApprisalAssessment::new("NaN score", f64::NAN, ApprisalStatus::Dismissed);
            assert!(serde_json::to_string(&non_finite).is_err());
        }
    }
}
