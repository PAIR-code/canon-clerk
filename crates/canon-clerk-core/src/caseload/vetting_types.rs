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

//! Core value types and normalization helpers for the `.vetting` namespace (`docs/architecture/nodes/vet.md` §3).

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Outcome of selective Pass 2 context-enriched re-vetting for a `vet` case
/// (`docs/architecture/nodes/vet.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum VettingRevetOutcome {
    /// Pass 2 context-enriched re-vetting cleared the case (`"vetted"`).
    Cleared,
    /// Pass 2 context-enriched re-vetting completed and the case remained `"contested"`.
    RemainedContested,
    /// Pass 2 was requested by low evidence sufficiency, but unified full-file context exceeded
    /// the discriminative budget; failed closed to `"contested"`.
    SkippedBudgetExceeded,
}

impl VettingRevetOutcome {
    /// Returns the canonical wire representation (`"cleared"`, `"remained_contested"`, or
    /// `"skipped_budget_exceeded"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cleared => "cleared",
            Self::RemainedContested => "remained_contested",
            Self::SkippedBudgetExceeded => "skipped_budget_exceeded",
        }
    }
}

/// Deterministically derived per-case prima facie compliance status (`docs/architecture/nodes/vet.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum VettingStatus {
    /// Active case passed high-confidence prima facie compliance vetting (`vetting_score >= threshold`).
    Vetted,
    /// Active case requires full judicial adjudication in `audit` (`vetting_score < threshold`).
    Contested,
}

impl VettingStatus {
    /// Returns the canonical wire representation (`"vetted"` or `"contested"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Vetted => "vetted",
            Self::Contested => "contested",
        }
    }

    /// Derives [`VettingStatus`] deterministically from `score` against `threshold`.
    pub fn from_score(score: f64, threshold: f64) -> Self {
        if score >= threshold {
            Self::Vetted
        } else {
            Self::Contested
        }
    }

    /// Derives [`VettingStatus`] deterministically from direct compliance `score` (`>= threshold`)
    /// and optional discriminative `exception_claim_score` (`< exception_threshold`).
    pub fn from_scores(
        score: f64,
        threshold: f64,
        exception_claim_score: Option<f64>,
        exception_threshold: f64,
    ) -> Self {
        let direct_ok = score >= threshold;
        let exception_ok = exception_claim_score.is_none_or(|exc| exc < exception_threshold);
        if direct_ok && exception_ok {
            Self::Vetted
        } else {
            Self::Contested
        }
    }
}

/// Validates that a vetting score or threshold is finite and within `[0.0, 1.0]`, normalizing `-0.0` to `0.0`.
///
/// # Errors
///
/// Returns an `Err` message if `score` is non-finite (`NaN`, `±inf`) or outside `[0.0, 1.0]`.
pub fn normalize_vetting_score(score: f64) -> Result<f64, String> {
    if !score.is_finite() {
        return Err("vetting_score must be a finite number in [0.0, 1.0]".to_string());
    }
    if !(0.0..=1.0).contains(&score) {
        return Err(format!(
            "vetting_score must be within [0.0, 1.0], got {score}"
        ));
    }
    Ok(if score == 0.0 { 0.0 } else { score })
}

pub(super) fn serialize_vetting_score<S>(score: &f64, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    let normalized = normalize_vetting_score(*score).map_err(serde::ser::Error::custom)?;
    serializer.serialize_f64(normalized)
}

pub(super) fn deserialize_vetting_score<'de, D>(deserializer: D) -> Result<f64, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = f64::deserialize(deserializer)?;
    normalize_vetting_score(raw).map_err(serde::de::Error::custom)
}

pub(super) fn serialize_optional_vetting_score<S>(
    score: &Option<f64>,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    match score {
        Some(value) => {
            let normalized = normalize_vetting_score(*value).map_err(serde::ser::Error::custom)?;
            serializer.serialize_some(&normalized)
        }
        None => serializer.serialize_none(),
    }
}

pub(super) fn deserialize_optional_vetting_score<'de, D>(
    deserializer: D,
) -> Result<Option<f64>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Option::<f64>::deserialize(deserializer)?;
    raw.map(normalize_vetting_score)
        .transpose()
        .map_err(serde::de::Error::custom)
}

pub(super) fn deserialize_sorted_string_list<'de, D>(
    deserializer: D,
) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let mut items = Vec::<String>::deserialize(deserializer)?;
    items.sort();
    items.dedup();
    Ok(items)
}

pub(super) fn serialize_sorted_string_list<S>(
    items: &[String],
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    let mut sorted = items.to_vec();
    sorted.sort();
    sorted.dedup();
    sorted.serialize(serializer)
}

pub(super) fn canonical_score_bits(score: f64) -> u64 {
    if score == 0.0 {
        0.0_f64.to_bits()
    } else {
        score.to_bits()
    }
}

/// Localized contested line span within an admitted file exhibit (`docs/architecture/nodes/vet.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ContestedSpan {
    /// Repository-relative POSIX path of the admitted file exhibit.
    pub path: String,
    /// Inclusive 1-based post-image start line in the target file (`>= 1`).
    pub start_line: usize,
    /// Inclusive 1-based post-image end line in the target file (`>= start_line`).
    pub end_line: usize,
    /// Continuous prima facie compliance score in `[0.0, 1.0]` for this span.
    #[serde(
        serialize_with = "serialize_vetting_score",
        deserialize_with = "deserialize_vetting_score"
    )]
    pub score: f64,
}

impl ContestedSpan {
    /// Normalizes line bounds (`start_line >= 1`, `end_line >= start_line`) and `-0.0` score.
    pub fn canonicalized(mut self) -> Self {
        self.start_line = self.start_line.max(1);
        self.end_line = self.end_line.max(self.start_line);
        if self.score == 0.0 {
            self.score = 0.0;
        }
        self
    }
}

impl PartialEq for ContestedSpan {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
            && self.start_line == other.start_line
            && self.end_line == other.end_line
            && canonical_score_bits(self.score) == canonical_score_bits(other.score)
    }
}

impl Eq for ContestedSpan {}

/// Deterministically normalizes, sorts by `(path, start_line, end_line)`, and deduplicates
/// contested spans (retaining the lowest score when two spans share identical coordinates).
pub fn canonicalize_contested_spans(spans: &mut Vec<ContestedSpan>) {
    for span in spans.iter_mut() {
        span.start_line = span.start_line.max(1);
        span.end_line = span.end_line.max(span.start_line);
        if span.score == 0.0 {
            span.score = 0.0;
        }
    }
    spans.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then_with(|| a.start_line.cmp(&b.start_line))
            .then_with(|| a.end_line.cmp(&b.end_line))
            .then_with(|| a.score.total_cmp(&b.score))
    });
    spans.dedup_by(|later, earlier| {
        later.path == earlier.path
            && later.start_line == earlier.start_line
            && later.end_line == earlier.end_line
    });
}

pub(super) fn deserialize_sorted_contested_spans<'de, D>(
    deserializer: D,
) -> Result<Vec<ContestedSpan>, D::Error>
where
    D: Deserializer<'de>,
{
    let mut spans = Vec::<ContestedSpan>::deserialize(deserializer)?;
    canonicalize_contested_spans(&mut spans);
    Ok(spans)
}

pub(super) fn serialize_sorted_contested_spans<S>(
    spans: &[ContestedSpan],
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    let mut sorted = spans.to_vec();
    canonicalize_contested_spans(&mut sorted);
    sorted.serialize(serializer)
}

/// Per-exhibit discriminative vetting scores for a single admitted file exhibit (`docs/architecture/nodes/vet.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ExhibitVettingScores {
    /// Continuous prima facie direct-compliance score in `[0.0, 1.0]` for this file exhibit.
    #[serde(
        serialize_with = "serialize_vetting_score",
        deserialize_with = "deserialize_vetting_score"
    )]
    pub vetting_score: f64,
    /// Optional discriminative exception-claim/reliance score in `[0.0, 1.0]` for this file exhibit.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub exception_claim_score: Option<f64>,
    /// Optional discriminative governed-construct presence score in `[0.0, 1.0]` for this file exhibit.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub construct_present_score: Option<f64>,
    /// Optional statute-aware exception-satisfaction score in `[0.0, 1.0]` (max across declared
    /// `Exception` clauses for this file exhibit); omitted when the canon declares zero `Exception` clauses.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub exception_satisfied_score: Option<f64>,
    /// Optional discriminative diff-triggered violation score in `[0.0, 1.0]` for this file exhibit;
    /// emitted strictly on diff filings and omitted on snapshot filings or legacy caseloads.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_vetting_score",
        deserialize_with = "deserialize_optional_vetting_score"
    )]
    pub diff_triggered_score: Option<f64>,
}

impl PartialEq for ExhibitVettingScores {
    fn eq(&self, other: &Self) -> bool {
        canonical_score_bits(self.vetting_score) == canonical_score_bits(other.vetting_score)
            && self.exception_claim_score.map(canonical_score_bits)
                == other.exception_claim_score.map(canonical_score_bits)
            && self.construct_present_score.map(canonical_score_bits)
                == other.construct_present_score.map(canonical_score_bits)
            && self.exception_satisfied_score.map(canonical_score_bits)
                == other.exception_satisfied_score.map(canonical_score_bits)
            && self.diff_triggered_score.map(canonical_score_bits)
                == other.diff_triggered_score.map(canonical_score_bits)
    }
}

impl Eq for ExhibitVettingScores {}
