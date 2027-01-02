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

//! Data plane models for the `.trial` namespace (`docs/architecture/nodes/trial.md` §3).

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;

/// Default affirmative `compliant` threshold for `trial` false-alarm clearance (`#802` / `#783`).
pub const DEFAULT_TRIAL_CLEAR_THRESHOLD: f64 = 0.80;

/// Default affirmative `violates` threshold for `trial` violation confirmation (`#802` / `#783`).
pub const DEFAULT_TRIAL_FAIL_THRESHOLD: f64 = 0.80;

/// Paired affirmative thresholds governing `trial` dual-noul routing.
#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
pub struct TrialThresholdBand {
    /// Affirmative `compliant` threshold in `[0.0, 1.0]` required to clear a `vet`-contested case.
    pub clear_threshold: f64,
    /// Affirmative `violates` threshold in `[0.0, 1.0]` required to confirm a violation and localize anchors.
    pub fail_threshold: f64,
}

impl Default for TrialThresholdBand {
    fn default() -> Self {
        Self {
            clear_threshold: DEFAULT_TRIAL_CLEAR_THRESHOLD,
            fail_threshold: DEFAULT_TRIAL_FAIL_THRESHOLD,
        }
    }
}

impl PartialEq for TrialThresholdBand {
    fn eq(&self, other: &Self) -> bool {
        canonical_score_bits(self.clear_threshold) == canonical_score_bits(other.clear_threshold)
            && canonical_score_bits(self.fail_threshold)
                == canonical_score_bits(other.fail_threshold)
    }
}

impl Eq for TrialThresholdBand {}

/// Final discriminative disposition assigned to a case by the `trial` stage.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum TrialDisposition {
    /// `vet`-contested false alarm cleared deterministically without invoking `audit`.
    Cleared,
    /// Confirmed violation carrying localized anchors into exegesis-first `audit`.
    Failed,
    /// Unresolved or exception-bearing case routed to full substantive `audit`.
    Escalated,
}

impl TrialDisposition {
    /// Returns the canonical wire representation (`"cleared"`, `"failed"`, or `"escalated"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cleared => "cleared",
            Self::Failed => "failed",
            Self::Escalated => "escalated",
        }
    }
}

/// Upstream funnel origin explaining how a case entered `trial`.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum TrialOrigin {
    /// Entered from `.vetting.contested_cases`.
    VetContested,
    /// Entered directly from `.dismissal.escalated_cases` (passthrough without sub-span localization).
    DismissEscalated,
    /// Entered from both `.dismissal.escalated_cases` and `.vetting.contested_cases`.
    Both,
}

impl TrialOrigin {
    /// Returns the canonical wire representation (`"vet_contested"`, `"dismiss_escalated"`, or `"both"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::VetContested => "vet_contested",
            Self::DismissEscalated => "dismiss_escalated",
            Self::Both => "both",
        }
    }
}

/// Structured reason explaining why a case routed to [`TrialDisposition::Escalated`].
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum TrialEscalationReason {
    /// Passed through from `.dismissal.escalated_cases` for full exception adjudication in `audit`.
    UnsanctionedException,
    /// Neither affirmative threshold activated (mid-band ambiguity).
    AmbiguousMidband,
    /// Both affirmative thresholds (`compliant` and `violates`) activated simultaneously.
    DualActivation,
    /// Exhibit slice exceeded discriminative context ceiling (`HTTP 400`); failed closed to `audit`.
    OversizedFallback,
    /// Non-localized (metadata-only or cross-file) case fell in the mid-band.
    NonLocalizedMidband,
}

impl TrialEscalationReason {
    /// Returns the canonical `snake_case` wire representation.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnsanctionedException => "unsanctioned_exception",
            Self::AmbiguousMidband => "ambiguous_midband",
            Self::DualActivation => "dual_activation",
            Self::OversizedFallback => "oversized_fallback",
            Self::NonLocalizedMidband => "non_localized_midband",
        }
    }
}

/// Validates that a trial score or threshold is finite and within `[0.0, 1.0]`, normalizing `-0.0` to `0.0`.
///
/// # Errors
///
/// Returns an `Err` message if `score` is non-finite (`NaN`, `±inf`) or outside `[0.0, 1.0]`.
pub fn normalize_trial_score(score: f64) -> Result<f64, String> {
    if !score.is_finite() {
        return Err("trial score must be a finite number in [0.0, 1.0]".to_string());
    }
    if !(0.0..=1.0).contains(&score) {
        return Err(format!(
            "trial score must be within [0.0, 1.0], got {score}"
        ));
    }
    Ok(if score == 0.0 { 0.0 } else { score })
}

fn canonical_score_bits(score: f64) -> u64 {
    if score == 0.0 {
        0.0_f64.to_bits()
    } else {
        score.to_bits()
    }
}

fn serialize_trial_score<S>(score: &f64, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    let normalized = normalize_trial_score(*score).map_err(serde::ser::Error::custom)?;
    serializer.serialize_f64(normalized)
}

fn deserialize_trial_score<'de, D>(deserializer: D) -> Result<f64, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = f64::deserialize(deserializer)?;
    normalize_trial_score(raw).map_err(serde::de::Error::custom)
}

fn serialize_optional_trial_score<S>(score: &Option<f64>, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    match score {
        Some(value) => {
            let normalized = normalize_trial_score(*value).map_err(serde::ser::Error::custom)?;
            serializer.serialize_some(&normalized)
        }
        None => serializer.serialize_none(),
    }
}

fn deserialize_optional_trial_score<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Option::<f64>::deserialize(deserializer)?;
    raw.map(normalize_trial_score)
        .transpose()
        .map_err(serde::de::Error::custom)
}

fn serialize_sorted_string_list<S>(items: &[String], serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    let mut sorted = items.to_vec();
    sorted.sort();
    sorted.dedup();
    sorted.serialize(serializer)
}

fn deserialize_sorted_string_list<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let mut items = Vec::<String>::deserialize(deserializer)?;
    items.sort();
    items.dedup();
    Ok(items)
}

/// Pre-localized violation line anchor produced by `trial` sub-span localization (`docs/architecture/nodes/trial.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct TrialAnchor {
    /// Repository-relative POSIX path of the admitted file exhibit.
    pub path: String,
    /// Inclusive 1-based post-image start line in the target file (`>= 1`).
    pub start_line: usize,
    /// Inclusive 1-based post-image end line in the target file (`>= start_line`).
    pub end_line: usize,
    /// Affirmative `violates` probability in `[0.0, 1.0]` for this localized span.
    #[serde(
        serialize_with = "serialize_trial_score",
        deserialize_with = "deserialize_trial_score"
    )]
    pub violation_score: f64,
}

impl TrialAnchor {
    /// Normalizes line bounds (`start_line >= 1`, `end_line >= start_line`) and `-0.0` score.
    #[must_use]
    pub fn canonicalized(mut self) -> Self {
        self.start_line = self.start_line.max(1);
        self.end_line = self.end_line.max(self.start_line);
        if self.violation_score == 0.0 {
            self.violation_score = 0.0;
        }
        self
    }
}

impl PartialEq for TrialAnchor {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
            && self.start_line == other.start_line
            && self.end_line == other.end_line
            && canonical_score_bits(self.violation_score)
                == canonical_score_bits(other.violation_score)
    }
}

impl Eq for TrialAnchor {}

/// Deterministically normalizes, sorts by `(path, start_line, end_line)`, and deduplicates
/// trial anchors (retaining the highest `violates` score when duplicate coordinates appear).
pub fn canonicalize_trial_anchors(anchors: &mut Vec<TrialAnchor>) {
    for anchor in anchors.iter_mut() {
        anchor.start_line = anchor.start_line.max(1);
        anchor.end_line = anchor.end_line.max(anchor.start_line);
        if anchor.violation_score == 0.0 {
            anchor.violation_score = 0.0;
        }
    }
    anchors.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then_with(|| a.start_line.cmp(&b.start_line))
            .then_with(|| a.end_line.cmp(&b.end_line))
            .then_with(|| b.violation_score.total_cmp(&a.violation_score))
    });
    anchors.dedup_by(|later, earlier| {
        later.path == earlier.path
            && later.start_line == earlier.start_line
            && later.end_line == earlier.end_line
    });
}

fn serialize_sorted_trial_anchors<S>(
    anchors: &[TrialAnchor],
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    let mut sorted = anchors.to_vec();
    canonicalize_trial_anchors(&mut sorted);
    sorted.serialize(serializer)
}

fn deserialize_sorted_trial_anchors<'de, D>(deserializer: D) -> Result<Vec<TrialAnchor>, D::Error>
where
    D: Deserializer<'de>,
{
    let mut anchors = Vec::<TrialAnchor>::deserialize(deserializer)?;
    canonicalize_trial_anchors(&mut anchors);
    Ok(anchors)
}

/// Per-case discriminative judgement and localization record in `.trial.cases` (`docs/architecture/nodes/trial.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct CanonTrialAssessment {
    /// Deterministic score summary and routing provenance string.
    pub trial_summary: String,
    /// Final discriminative disposition (`cleared`, `failed`, or `escalated`).
    pub disposition: TrialDisposition,
    /// Upstream funnel origin (`vet_contested`, `dismiss_escalated`, or `both`).
    pub origin: TrialOrigin,
    /// Escalation reason when `disposition == Escalated`; omitted otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escalation_reason: Option<TrialEscalationReason>,
    /// Affirmative `compliant` probability in `[0.0, 1.0]`; omitted on direct passthroughs and oversized fallbacks.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_trial_score",
        deserialize_with = "deserialize_optional_trial_score"
    )]
    pub compliant_score: Option<f64>,
    /// Affirmative `violates` probability in `[0.0, 1.0]`; omitted on direct passthroughs and oversized fallbacks.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_trial_score",
        deserialize_with = "deserialize_optional_trial_score"
    )]
    pub violates_score: Option<f64>,
    /// Stably sorted localized violation anchors; omitted when empty.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        serialize_with = "serialize_sorted_trial_anchors",
        deserialize_with = "deserialize_sorted_trial_anchors"
    )]
    pub anchors: Vec<TrialAnchor>,
}

impl PartialEq for CanonTrialAssessment {
    fn eq(&self, other: &Self) -> bool {
        self.trial_summary == other.trial_summary
            && self.disposition == other.disposition
            && self.origin == other.origin
            && self.escalation_reason == other.escalation_reason
            && self.compliant_score.map(canonical_score_bits)
                == other.compliant_score.map(canonical_score_bits)
            && self.violates_score.map(canonical_score_bits)
                == other.violates_score.map(canonical_score_bits)
            && self.anchors == other.anchors
    }
}

impl Eq for CanonTrialAssessment {}

/// Cumulative `.trial` namespace on `Caseload` (`docs/architecture/nodes/trial.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct CaseloadTrial {
    /// Per-case discriminative trial assessments keyed by canonical canon identifier.
    #[serde(default)]
    pub cases: BTreeMap<String, CanonTrialAssessment>,
    /// Stably sorted canon identifiers cleared deterministically by `trial`.
    #[serde(
        default,
        serialize_with = "serialize_sorted_string_list",
        deserialize_with = "deserialize_sorted_string_list"
    )]
    pub cleared_cases: Vec<String>,
    /// Stably sorted canon identifiers confirmed as violations with localized anchors.
    #[serde(
        default,
        serialize_with = "serialize_sorted_string_list",
        deserialize_with = "deserialize_sorted_string_list"
    )]
    pub failed_cases: Vec<String>,
    /// Stably sorted canon identifiers routed to full substantive adjudication in `audit`.
    #[serde(
        default,
        serialize_with = "serialize_sorted_string_list",
        deserialize_with = "deserialize_sorted_string_list"
    )]
    pub escalated_cases: Vec<String>,
    /// Effective affirmative `compliant` clearance threshold applied during `trial`, if recorded.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_trial_score",
        deserialize_with = "deserialize_optional_trial_score"
    )]
    pub clear_threshold: Option<f64>,
    /// Effective affirmative `violates` failure threshold applied during `trial`, if recorded.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_optional_trial_score",
        deserialize_with = "deserialize_optional_trial_score"
    )]
    pub fail_threshold: Option<f64>,
}

impl PartialEq for CaseloadTrial {
    fn eq(&self, other: &Self) -> bool {
        self.cases == other.cases
            && self.cleared_cases == other.cleared_cases
            && self.failed_cases == other.failed_cases
            && self.escalated_cases == other.escalated_cases
            && self.clear_threshold.map(canonical_score_bits)
                == other.clear_threshold.map(canonical_score_bits)
            && self.fail_threshold.map(canonical_score_bits)
                == other.fail_threshold.map(canonical_score_bits)
    }
}

impl Eq for CaseloadTrial {}

impl CaseloadTrial {
    /// Constructs a [`CaseloadTrial`] from per-case assessments, canonicalizing anchor order
    /// and deriving stably sorted `cleared_cases`, `failed_cases`, and `escalated_cases` partitions.
    #[must_use]
    pub fn from_cases(mut cases: BTreeMap<String, CanonTrialAssessment>) -> Self {
        let mut cleared_cases = Vec::new();
        let mut failed_cases = Vec::new();
        let mut escalated_cases = Vec::new();

        for (canon, assessment) in &mut cases {
            canonicalize_trial_anchors(&mut assessment.anchors);
            match assessment.disposition {
                TrialDisposition::Cleared => cleared_cases.push(canon.clone()),
                TrialDisposition::Failed => failed_cases.push(canon.clone()),
                TrialDisposition::Escalated => escalated_cases.push(canon.clone()),
            }
        }

        Self {
            cases,
            cleared_cases,
            failed_cases,
            escalated_cases,
            clear_threshold: None,
            fail_threshold: None,
        }
    }

    /// Persists the effective [`TrialThresholdBand`] applied during `trial` routing.
    #[must_use]
    pub fn with_thresholds(mut self, band: TrialThresholdBand) -> Self {
        self.clear_threshold = Some(if band.clear_threshold == 0.0 {
            0.0
        } else {
            band.clear_threshold
        });
        self.fail_threshold = Some(if band.fail_threshold == 0.0 {
            0.0
        } else {
            band.fail_threshold
        });
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_caseload_trial_from_cases_partitions_and_canonicalizes_anchors() {
        let mut cases = BTreeMap::new();
        cases.insert(
            "standard:a/rule".to_string(),
            CanonTrialAssessment {
                trial_summary: "Cleared (compliant=0.92, violates=0.05).".to_string(),
                disposition: TrialDisposition::Cleared,
                origin: TrialOrigin::VetContested,
                escalation_reason: None,
                compliant_score: Some(0.92),
                violates_score: Some(0.05),
                anchors: Vec::new(),
            },
        );
        cases.insert(
            "standard:b/rule".to_string(),
            CanonTrialAssessment {
                trial_summary: "Failed (violates=0.95, compliant=0.04).".to_string(),
                disposition: TrialDisposition::Failed,
                origin: TrialOrigin::VetContested,
                escalation_reason: None,
                compliant_score: Some(0.04),
                violates_score: Some(0.95),
                anchors: vec![
                    TrialAnchor {
                        path: "src/b.rs".to_string(),
                        start_line: 20,
                        end_line: 24,
                        violation_score: 0.91,
                    },
                    TrialAnchor {
                        path: "src/a.rs".to_string(),
                        start_line: 5,
                        end_line: 8,
                        violation_score: 0.88,
                    },
                    TrialAnchor {
                        path: "src/a.rs".to_string(),
                        start_line: 5,
                        end_line: 8,
                        violation_score: 0.96,
                    },
                ],
            },
        );
        cases.insert(
            "standard:c/rule".to_string(),
            CanonTrialAssessment {
                trial_summary: "Escalated from dismiss (unsanctioned_exception).".to_string(),
                disposition: TrialDisposition::Escalated,
                origin: TrialOrigin::DismissEscalated,
                escalation_reason: Some(TrialEscalationReason::UnsanctionedException),
                compliant_score: None,
                violates_score: None,
                anchors: Vec::new(),
            },
        );

        let trial = CaseloadTrial::from_cases(cases).with_thresholds(TrialThresholdBand::default());
        assert_eq!(trial.cleared_cases, vec!["standard:a/rule"]);
        assert_eq!(trial.failed_cases, vec!["standard:b/rule"]);
        assert_eq!(trial.escalated_cases, vec!["standard:c/rule"]);
        assert_eq!(trial.clear_threshold, Some(DEFAULT_TRIAL_CLEAR_THRESHOLD));
        assert_eq!(trial.fail_threshold, Some(DEFAULT_TRIAL_FAIL_THRESHOLD));

        let failed = &trial.cases["standard:b/rule"];
        assert_eq!(failed.anchors.len(), 2);
        assert_eq!(failed.anchors[0].path, "src/a.rs");
        assert_eq!(failed.anchors[0].violation_score, 0.96);
        assert_eq!(failed.anchors[1].path, "src/b.rs");

        let json = serde_json::to_string(&trial).expect("serialize CaseloadTrial");
        let decoded: CaseloadTrial =
            serde_json::from_str(&json).expect("deserialize CaseloadTrial");
        assert_eq!(decoded, trial);
    }
}
