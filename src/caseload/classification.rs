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

//! Data plane models for the `.classification` namespace (`docs/architecture/nodes/classify.md` §3).

use super::discovery::ActiveExhibits;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;

/// Default semantic classification threshold in `[0.0, 1.0]` (`docs/architecture/nodes/classify.md` §3).
pub const DEFAULT_CLASSIFY_THRESHOLD: f64 = 0.5;

/// Validates that a semantic classification score or threshold is finite and within `[0.0, 1.0]`,
/// normalizing `-0.0` to `0.0`.
///
/// # Errors
///
/// Returns `Err` with a descriptive diagnostic message when `score` is non-finite or outside `[0.0, 1.0]`.
pub fn normalize_classification_score(score: f64) -> Result<f64, String> {
    if !score.is_finite() {
        return Err("classification score must be a finite number in [0.0, 1.0]".to_string());
    }
    if !(0.0..=1.0).contains(&score) {
        return Err(format!(
            "classification score must be within [0.0, 1.0], got {score}"
        ));
    }
    Ok(if score == 0.0 { 0.0 } else { score })
}

fn serialize_score<S>(score: &f64, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    let normalized = normalize_classification_score(*score).map_err(serde::ser::Error::custom)?;
    serializer.serialize_f64(normalized)
}

fn deserialize_score<'de, D>(deserializer: D) -> Result<f64, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = f64::deserialize(deserializer)?;
    normalize_classification_score(raw).map_err(serde::de::Error::custom)
}

fn canonical_score_bits(score: f64) -> u64 {
    if score == 0.0 {
        0.0_f64.to_bits()
    } else {
        score.to_bits()
    }
}

/// Multi-label semantic exhibit classification scores and resolved pipeline projection captured
/// during the `classify` stage (`docs/architecture/nodes/classify.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct CaseloadClassification {
    /// Effective `[0.0, 1.0]` decision threshold applied when folding raw scores into class matches.
    #[serde(
        serialize_with = "serialize_score",
        deserialize_with = "deserialize_score"
    )]
    pub threshold: f64,
    /// Per-exhibit continuous `[0.0, 1.0]` scores keyed by `(exhibit_path -> (semantic_class -> score))`.
    #[serde(default)]
    pub scores: BTreeMap<String, BTreeMap<String, f64>>,
    /// Pipeline mode only: surviving candidate canons after resolving deferred `semantic-class:` rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate_canons: Option<Vec<String>>,
    /// Pipeline mode only: pruned active exhibits retained by at least one surviving candidate canon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_exhibits: Option<ActiveExhibits>,
    /// Pipeline mode only: resolved trigger intersection map (`canon_ref -> matched exhibits`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triggers_join: Option<BTreeMap<String, Vec<String>>>,
    /// Optional non-fatal diagnostic anomalies encountered during classification.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub anomalies: Vec<String>,
}

impl CaseloadClassification {
    /// Constructs a standalone classification record with raw per-exhibit scores and threshold.
    ///
    /// `threshold` must be finite and within `[0.0, 1.0]` (`-0.0` normalizes to `0.0`);
    /// non-finite or out-of-range values fall back to [`DEFAULT_CLASSIFY_THRESHOLD`].
    #[must_use]
    pub fn standalone(threshold: f64, scores: BTreeMap<String, BTreeMap<String, f64>>) -> Self {
        Self {
            threshold: normalize_classification_score(threshold)
                .unwrap_or(DEFAULT_CLASSIFY_THRESHOLD),
            scores,
            candidate_canons: None,
            active_exhibits: None,
            triggers_join: None,
            anomalies: Vec::new(),
        }
    }

    /// Returns `true` when `scores` already contains calibrated values for every `(exhibit, slug)`
    /// pair in `demanded` (enabling zero-call local threshold re-folding).
    #[must_use]
    pub fn covers_demanded(&self, demanded: &BTreeMap<String, Vec<String>>) -> bool {
        demanded.iter().all(|(exhibit, slugs)| {
            self.scores.get(exhibit).is_some_and(|exhibit_scores| {
                slugs.iter().all(|slug| exhibit_scores.contains_key(slug))
            })
        })
    }
}

impl PartialEq for CaseloadClassification {
    fn eq(&self, other: &Self) -> bool {
        if canonical_score_bits(self.threshold) != canonical_score_bits(other.threshold)
            || self.candidate_canons != other.candidate_canons
            || self.active_exhibits != other.active_exhibits
            || self.triggers_join != other.triggers_join
            || self.anomalies != other.anomalies
            || self.scores.len() != other.scores.len()
        {
            return false;
        }
        self.scores.iter().all(|(path, map)| {
            other.scores.get(path).is_some_and(|other_map| {
                map.len() == other_map.len()
                    && map.iter().all(|(slug, score)| {
                        other_map.get(slug).is_some_and(|other_score| {
                            canonical_score_bits(*score) == canonical_score_bits(*other_score)
                        })
                    })
            })
        })
    }
}

impl Eq for CaseloadClassification {}
