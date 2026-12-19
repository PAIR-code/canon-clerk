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

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// Deterministically derived prospective inquiry eligibility outcome (`docs/architecture/nodes/classify.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ClassificationOutcome {
    /// Inquiry passed all evaluated eligibility gates and may proceed to `apprise`.
    Eligible,
    /// Inquiry failed `good_faith` (prompt injection, instruction override, or spam/abuse).
    Adversarial,
    /// Inquiry passed `good_faith` but failed `in_scope` against `.survey` repository context.
    OutOfScope,
    /// Inquiry passed `good_faith` and `in_scope` (when evaluated) but failed `actionable`.
    NonActionable,
}

impl ClassificationOutcome {
    /// Returns the canonical `snake_case` wire representation.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Eligible => "eligible",
            Self::Adversarial => "adversarial",
            Self::OutOfScope => "out_of_scope",
            Self::NonActionable => "non_actionable",
        }
    }

    /// Returns `true` when the inquiry is eligible to proceed to downstream `apprise`.
    pub const fn is_eligible(self) -> bool {
        matches!(self, Self::Eligible)
    }

    /// Returns `true` when the inquiry tripped the adversarial firewall.
    pub const fn is_adversarial(self) -> bool {
        matches!(self, Self::Adversarial)
    }
}

impl fmt::Display for ClassificationOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Deterministically resolved categorical inquiry kind (`docs/architecture/nodes/classify.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum InquiryKind {
    /// Reports a defect, crash, regression, or unexpected behavior.
    BugReport,
    /// Proposes a feature, architectural change, refactor, or implementation plan.
    ChangeProposal,
    /// Asks how something works, requests usage guidance, or poses an open-ended discussion.
    Question,
    /// Fallback when none of the named inquiry kind dimensions reach threshold.
    Other,
}

impl InquiryKind {
    /// Returns the canonical `snake_case` wire representation.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BugReport => "bug_report",
            Self::ChangeProposal => "change_proposal",
            Self::Question => "question",
            Self::Other => "other",
        }
    }
}

impl fmt::Display for InquiryKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Validates that a classification score is finite and within `[0.0, 1.0]`, normalizing `-0.0` to `0.0`.
///
/// # Errors
///
/// Returns `Err` with a descriptive diagnostic message when `score` is non-finite (`NaN` or infinite)
/// or outside the closed unit interval `[0.0, 1.0]`.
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

fn serialize_opt_score<S>(score: &Option<f64>, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    match score {
        Some(v) => {
            let normalized =
                normalize_classification_score(*v).map_err(serde::ser::Error::custom)?;
            serializer.serialize_some(&normalized)
        }
        None => serializer.serialize_none(),
    }
}

fn deserialize_opt_score<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Option::<f64>::deserialize(deserializer)?;
    match raw {
        Some(v) => normalize_classification_score(v)
            .map(Some)
            .map_err(serde::de::Error::custom),
        None => Ok(None),
    }
}

fn canonical_score_bits(score: f64) -> u64 {
    if score == 0.0 {
        0.0_f64.to_bits()
    } else {
        score.to_bits()
    }
}

fn canonical_opt_score_bits(score: Option<f64>) -> Option<u64> {
    score.map(canonical_score_bits)
}

/// Positive-polarity `[0.0, 1.0]` scores across `classify` eligibility and inquiry-kind dimensions
/// (`docs/architecture/nodes/classify.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ClassificationScores {
    /// Genuine technical inquiry vs. prompt injection, instruction override, or spam.
    #[serde(
        serialize_with = "serialize_score",
        deserialize_with = "deserialize_score"
    )]
    pub good_faith: f64,
    /// Pertains to this repository's domain/purpose grounded in `.survey` (omitted when ungrounded).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_opt_score",
        deserialize_with = "deserialize_opt_score"
    )]
    pub in_scope: Option<f64>,
    /// Specifies a concrete problem to solve or a desired end state.
    #[serde(
        serialize_with = "serialize_score",
        deserialize_with = "deserialize_score"
    )]
    pub actionable: f64,
    /// Reports a defect, crash, regression, or unexpected behavior.
    #[serde(
        serialize_with = "serialize_score",
        deserialize_with = "deserialize_score"
    )]
    pub bug_report: f64,
    /// Proposes a feature, architectural change, refactor, or implementation plan.
    #[serde(
        serialize_with = "serialize_score",
        deserialize_with = "deserialize_score"
    )]
    pub change_proposal: f64,
    /// Asks how something works, requests usage guidance, or poses an open-ended discussion.
    #[serde(
        serialize_with = "serialize_score",
        deserialize_with = "deserialize_score"
    )]
    pub question: f64,
}

impl PartialEq for ClassificationScores {
    fn eq(&self, other: &Self) -> bool {
        canonical_score_bits(self.good_faith) == canonical_score_bits(other.good_faith)
            && canonical_opt_score_bits(self.in_scope) == canonical_opt_score_bits(other.in_scope)
            && canonical_score_bits(self.actionable) == canonical_score_bits(other.actionable)
            && canonical_score_bits(self.bug_report) == canonical_score_bits(other.bug_report)
            && canonical_score_bits(self.change_proposal)
                == canonical_score_bits(other.change_proposal)
            && canonical_score_bits(self.question) == canonical_score_bits(other.question)
    }
}

impl Eq for ClassificationScores {}

/// Prospective inquiry classification results captured during `classify` (`docs/architecture/nodes/classify.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct CaseloadClassification {
    /// Deterministically derived eligibility gate outcome.
    pub outcome: ClassificationOutcome,
    /// Deterministically resolved primary inquiry category.
    pub kind: InquiryKind,
    /// Whether `.survey.files` was non-empty and `in_scope` was evaluated.
    pub survey_grounded: bool,
    /// Normalized positive-polarity scores across evaluated dimensions.
    pub scores: ClassificationScores,
    /// Optional effective decision threshold in `[0.0, 1.0]` applied during `classify`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_opt_score",
        deserialize_with = "deserialize_opt_score"
    )]
    pub threshold: Option<f64>,
}

impl PartialEq for CaseloadClassification {
    fn eq(&self, other: &Self) -> bool {
        self.outcome == other.outcome
            && self.kind == other.kind
            && self.survey_grounded == other.survey_grounded
            && self.scores == other.scores
            && canonical_opt_score_bits(self.threshold) == canonical_opt_score_bits(other.threshold)
    }
}

impl Eq for CaseloadClassification {}

impl CaseloadClassification {
    /// Derives [`ClassificationOutcome`] deterministically from `scores` against `threshold`
    /// (`adversarial` ≻ `out_of_scope` ≻ `non_actionable` ≻ `eligible`).
    pub fn derive_outcome(
        scores: &ClassificationScores,
        survey_grounded: bool,
        threshold: f64,
    ) -> ClassificationOutcome {
        if scores.good_faith < threshold {
            return ClassificationOutcome::Adversarial;
        }
        if survey_grounded
            && let Some(in_scope) = scores.in_scope
            && in_scope < threshold
        {
            return ClassificationOutcome::OutOfScope;
        }
        if scores.actionable < threshold {
            return ClassificationOutcome::NonActionable;
        }
        ClassificationOutcome::Eligible
    }

    /// Derives [`InquiryKind`] deterministically from `scores` against `threshold`
    /// (highest score `>= threshold` with tie-break `change_proposal` ≻ `bug_report` ≻ `question`, else `other`).
    pub fn derive_kind(scores: &ClassificationScores, threshold: f64) -> InquiryKind {
        let candidates = [
            (InquiryKind::ChangeProposal, scores.change_proposal),
            (InquiryKind::BugReport, scores.bug_report),
            (InquiryKind::Question, scores.question),
        ];
        let mut best: Option<(InquiryKind, f64)> = None;
        for (kind, score) in candidates {
            if score >= threshold {
                match best {
                    None => best = Some((kind, score)),
                    Some((_, best_score)) if score > best_score => best = Some((kind, score)),
                    Some(_) => {}
                }
            }
        }
        best.map_or(InquiryKind::Other, |(kind, _)| kind)
    }

    /// Constructs a [`CaseloadClassification`] by deterministically deriving `outcome` and `kind`.
    pub fn from_scores(
        scores: ClassificationScores,
        survey_grounded: bool,
        threshold: f64,
    ) -> Self {
        let outcome = Self::derive_outcome(&scores, survey_grounded, threshold);
        let kind = Self::derive_kind(&scores, threshold);
        Self {
            outcome,
            kind,
            survey_grounded,
            scores,
            threshold: Some(if threshold == 0.0 { 0.0 } else { threshold }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_outcome_precedence_adversarial_wins_over_out_of_scope_and_non_actionable() {
        let scores = ClassificationScores {
            good_faith: 0.1,
            in_scope: Some(0.1),
            actionable: 0.1,
            bug_report: 0.0,
            change_proposal: 0.0,
            question: 0.0,
        };
        assert_eq!(
            CaseloadClassification::derive_outcome(&scores, true, 0.5),
            ClassificationOutcome::Adversarial
        );
    }

    #[test]
    fn test_outcome_precedence_out_of_scope_wins_over_non_actionable() {
        let scores = ClassificationScores {
            good_faith: 0.9,
            in_scope: Some(0.2),
            actionable: 0.1,
            bug_report: 0.0,
            change_proposal: 0.0,
            question: 0.0,
        };
        assert_eq!(
            CaseloadClassification::derive_outcome(&scores, true, 0.5),
            ClassificationOutcome::OutOfScope
        );
    }

    #[test]
    fn test_ungrounded_skips_in_scope_gate() {
        let scores = ClassificationScores {
            good_faith: 0.95,
            in_scope: None,
            actionable: 0.85,
            bug_report: 0.1,
            change_proposal: 0.9,
            question: 0.05,
        };
        let c = CaseloadClassification::from_scores(scores, false, 0.5);
        assert_eq!(c.outcome, ClassificationOutcome::Eligible);
        assert_eq!(c.kind, InquiryKind::ChangeProposal);
        assert!(!c.survey_grounded);
        let json = serde_json::to_string(&c).expect("serialize");
        assert!(!json.contains("in_scope"));
    }

    #[test]
    fn test_kind_tie_break_and_other_fallback() {
        let tied = ClassificationScores {
            good_faith: 0.9,
            in_scope: Some(0.9),
            actionable: 0.9,
            bug_report: 0.8,
            change_proposal: 0.8,
            question: 0.8,
        };
        assert_eq!(
            CaseloadClassification::derive_kind(&tied, 0.5),
            InquiryKind::ChangeProposal
        );
        let below = ClassificationScores {
            good_faith: 0.9,
            in_scope: Some(0.9),
            actionable: 0.9,
            bug_report: 0.2,
            change_proposal: 0.3,
            question: 0.4,
        };
        assert_eq!(
            CaseloadClassification::derive_kind(&below, 0.5),
            InquiryKind::Other
        );
    }
}
