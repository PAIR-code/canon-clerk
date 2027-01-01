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

//! Empirical metrics and threshold-band sweeps for `trial` calibration.

use super::super::calibration::compute_auroc;
use super::tiler::LineRange;
use super::{CaseOrigin, ExpectedTrialOutcome, TrialCalibrationManifest};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Threshold band controlling affirmative-polarity routing in `trial` calibration.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct ThresholdBand {
    /// Minimum affirmative `compliant` probability in `[0.0, 1.0]` to route a case to `cleared`.
    pub clear_threshold: f64,
    /// Minimum affirmative `violates` probability in `[0.0, 1.0]` to route a case to `failed`.
    pub fail_threshold: f64,
}

/// Closed routing disposition predicted by `trial` calibration for a single case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PredictedTrialDisposition {
    Cleared,
    Failed,
    Escalated,
}

/// Per-span affirmative probability scores from a single shared-prefix decision pass.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SpanScore {
    /// Lexical span fence identifier (e.g. `"S1"`).
    pub span_id: String,
    /// Inclusive 1-based line coordinate range in the post-image file.
    pub range: LineRange,
    /// Affirmative probability in `[0.0, 1.0]` that this span complies with the canon.
    pub compliant_score: f64,
    /// Affirmative probability in `[0.0, 1.0]` that this span violates the canon.
    pub violates_score: f64,
}

/// Raw per-case score record persisted in JSON reports for offline threshold re-folding.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct CaseRawScores {
    /// Whole-exhibit affirmative compliance probability in `[0.0, 1.0]`.
    pub compliant_score: f64,
    /// Whole-exhibit affirmative violation probability in `[0.0, 1.0]`.
    pub violates_score: f64,
    /// Per-span affirmative probabilities sorted by `(start_line, end_line)`.
    pub span_scores: Vec<SpanScore>,
}

/// Evaluated routing and localization outcome for a single golden case.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct CaseCalibrationResult {
    /// Unique golden case identifier.
    pub id: String,
    /// Canonical canon reference evaluated against the exhibit.
    pub canon: String,
    /// Realistic repository path presented to the decision model.
    pub virtual_path: String,
    /// Upstream funnel origin of this case.
    pub origin: CaseOrigin,
    /// Ground-truth expected outcome.
    pub expected_outcome: ExpectedTrialOutcome,
    /// Ground-truth failing line range when `expected_outcome == ExpectedTrialOutcome::Violation`;
    /// `None` for non-violating (`cleared` or `escalated`) cases.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_range: Option<LineRange>,
    /// Routing disposition predicted under the active [`ThresholdBand`].
    pub predicted: PredictedTrialDisposition,
    /// Effective whole-exhibit `compliant` score in `[0.0, 1.0]`.
    pub compliant_score: f64,
    /// Effective violation score in `[0.0, 1.0]` (`max(whole, max_span)`).
    pub effective_violates_score: f64,
    /// Top-scoring span anchor selected by the `violates` noul, or `None` when the exhibit had no
    /// tiled sub-spans.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_anchor: Option<SpanScore>,
    /// Whether `top_anchor` overlaps `expected_range` for ground-truth violations (`None` for
    /// non-violation cases).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_hit: Option<bool>,
}

/// Quantitative score-separation metrics for one affirmative-polarity noul family.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct PolarityMetrics {
    /// Exact Mann-Whitney U AUROC in `[0.0, 1.0]` (`None` when either class is empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auroc: Option<f64>,
    /// Mean score on ground-truth positive cases (`None` when no positives exist).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_positive: Option<f64>,
    /// Mean score on ground-truth negative cases (`None` when no negatives exist).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_negative: Option<f64>,
    /// Positive-minus-negative mean score margin (`None` when either class is empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_margin: Option<f64>,
}

/// Routing summary for a single candidate [`ThresholdBand`] in the offline sweep table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ThresholdSweepRow {
    /// Candidate threshold band evaluated.
    pub band: ThresholdBand,
    /// Count of ground-truth violations routed to `failed`.
    pub violations_failed: usize,
    /// Count of ground-truth violations routed to `escalated` (safe fallback to `audit`).
    pub violations_escalated: usize,
    /// Count of ground-truth violations erroneously routed to `cleared` (false negatives).
    pub violations_cleared: usize,
    /// Count of ground-truth `cleared` false alarms cleared by `trial` without waking `audit`.
    pub false_alarms_cleared: usize,
    /// Count of ground-truth `cleared` false alarms routed to `escalated`.
    pub false_alarms_escalated: usize,
    /// Count of ground-truth `cleared` false alarms erroneously routed to `failed` (false CI failures).
    pub false_alarms_failed: usize,
}

/// Complete `trial` calibration report emitted as Markdown or JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct TrialCalibrationReport {
    /// Resolved decision model identifier used to generate scores.
    pub model: String,
    /// Active threshold band used to classify `cases`.
    pub band: ThresholdBand,
    /// Separation metrics for the affirmative `violates` noul (`violation` vs. `cleared`).
    pub violates_metrics: PolarityMetrics,
    /// Separation metrics for the affirmative `compliant` noul (`cleared` vs. `violation`).
    pub compliant_metrics: PolarityMetrics,
    /// Count of ground-truth violations whose top-scoring `violates` span overlapped `expected_range`.
    pub localization_hits: usize,
    /// Total ground-truth violations with an `expected_range`.
    pub localization_total: usize,
    /// Per-case evaluation results sorted stably by `id`.
    pub cases: Vec<CaseCalibrationResult>,
    /// Candidate threshold-band sweep rows sorted by `(clear_threshold, fail_threshold)`.
    pub sweep: Vec<ThresholdSweepRow>,
    /// Raw per-case scores keyed by case `id` for offline `--scores-json` re-folding.
    pub raw_scores: BTreeMap<String, CaseRawScores>,
}

/// Paired affirmative compliance and violation probabilities for a single case.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct CaseScorePair {
    /// Whole-exhibit affirmative `compliant` probability in `[0.0, 1.0]`.
    pub compliant_score: f64,
    /// Effective affirmative `violates` probability in `[0.0, 1.0]` (`max(whole, max_span)`).
    pub effective_violates_score: f64,
}

/// Classifies a single case using strictly affirmative-polarity threshold comparisons (`>=`).
///
/// Cases originating from `dismiss.escalated` are always routed to
/// [`PredictedTrialDisposition::Escalated`] so exception nuance remains with `audit`.
#[must_use]
pub(super) fn classify_case_disposition(
    origin: CaseOrigin,
    scores: CaseScorePair,
    band: ThresholdBand,
) -> PredictedTrialDisposition {
    if origin == CaseOrigin::DismissEscalated {
        return PredictedTrialDisposition::Escalated;
    }
    let activates_fail = scores.effective_violates_score >= band.fail_threshold;
    let activates_clear = scores.compliant_score >= band.clear_threshold;
    match (activates_fail, activates_clear) {
        (true, false) => PredictedTrialDisposition::Failed,
        (false, true) => PredictedTrialDisposition::Cleared,
        _ => PredictedTrialDisposition::Escalated,
    }
}

fn compute_polarity_metrics(pos: &[f64], neg: &[f64]) -> PolarityMetrics {
    let mean_positive = if pos.is_empty() {
        None
    } else {
        Some(pos.iter().sum::<f64>() / pos.len() as f64)
    };
    let mean_negative = if neg.is_empty() {
        None
    } else {
        Some(neg.iter().sum::<f64>() / neg.len() as f64)
    };
    let mean_margin = match (mean_positive, mean_negative) {
        (Some(p), Some(n)) => Some(p - n),
        _ => None,
    };
    PolarityMetrics {
        auroc: compute_auroc(pos, neg),
        mean_positive,
        mean_negative,
        mean_margin,
    }
}

const CANDIDATE_SWEEP_BANDS: [ThresholdBand; 6] = [
    ThresholdBand {
        clear_threshold: 0.70,
        fail_threshold: 0.70,
    },
    ThresholdBand {
        clear_threshold: 0.75,
        fail_threshold: 0.75,
    },
    ThresholdBand {
        clear_threshold: 0.80,
        fail_threshold: 0.80,
    },
    ThresholdBand {
        clear_threshold: 0.85,
        fail_threshold: 0.80,
    },
    ThresholdBand {
        clear_threshold: 0.85,
        fail_threshold: 0.85,
    },
    ThresholdBand {
        clear_threshold: 0.90,
        fail_threshold: 0.85,
    },
];

fn evaluate_single_case(
    case: &super::TrialCalibrationCase,
    raw: Option<&CaseRawScores>,
    band: ThresholdBand,
) -> CaseCalibrationResult {
    let compliant_score = raw.map_or(0.5, |r| r.compliant_score);
    let whole_violates = raw.map_or(0.5, |r| r.violates_score);
    let top_anchor = raw.and_then(|r| {
        r.span_scores
            .iter()
            .max_by(|a, b| {
                a.violates_score
                    .total_cmp(&b.violates_score)
                    .then_with(|| b.range.cmp(&a.range))
            })
            .cloned()
    });
    let max_span_violates = top_anchor
        .as_ref()
        .map_or(whole_violates, |s| s.violates_score);
    let effective_violates_score = whole_violates.max(max_span_violates);
    let expected_range = case.expected_range();
    let anchor_hit = if case.expected_outcome == ExpectedTrialOutcome::Violation {
        expected_range.map(|exp| {
            top_anchor
                .as_ref()
                .is_some_and(|anchor| anchor.range.overlaps(exp))
        })
    } else {
        None
    };
    let predicted = classify_case_disposition(
        case.origin,
        CaseScorePair {
            compliant_score,
            effective_violates_score,
        },
        band,
    );

    CaseCalibrationResult {
        id: case.id.clone(),
        canon: case.canon.clone(),
        virtual_path: case.virtual_path.clone(),
        origin: case.origin,
        expected_outcome: case.expected_outcome,
        expected_range,
        predicted,
        compliant_score,
        effective_violates_score,
        top_anchor,
        anchor_hit,
    }
}

/// Computes a full [`TrialCalibrationReport`] from a golden manifest and raw per-case scores.
///
/// Results in `cases` are stably sorted by case `id`.
#[must_use]
pub(crate) fn compute_trial_calibration_report(
    manifest: &TrialCalibrationManifest,
    raw_scores: &BTreeMap<String, CaseRawScores>,
    band: ThresholdBand,
    model: &str,
) -> TrialCalibrationReport {
    let mut viol_pos = Vec::new();
    let mut viol_neg = Vec::new();
    let mut comp_pos = Vec::new();
    let mut comp_neg = Vec::new();

    let mut sorted_cases = manifest.cases.clone();
    sorted_cases.sort_by(|a, b| a.id.cmp(&b.id));

    let results: Vec<CaseCalibrationResult> = sorted_cases
        .iter()
        .map(|case| evaluate_single_case(case, raw_scores.get(&case.id), band))
        .collect();

    let mut localization_hits = 0usize;
    let mut localization_total = 0usize;
    for item in &results {
        if item.origin == CaseOrigin::VetContested {
            match item.expected_outcome {
                ExpectedTrialOutcome::Violation => {
                    viol_pos.push(item.effective_violates_score);
                    comp_neg.push(item.compliant_score);
                }
                ExpectedTrialOutcome::Cleared => {
                    viol_neg.push(item.effective_violates_score);
                    comp_pos.push(item.compliant_score);
                }
                ExpectedTrialOutcome::Escalated => {}
            }
        }
        if let Some(hit) = item.anchor_hit {
            localization_total += 1;
            if hit {
                localization_hits += 1;
            }
        }
    }

    let sweep = CANDIDATE_SWEEP_BANDS
        .into_iter()
        .map(|cand| evaluate_sweep_band(&results, cand))
        .collect();

    TrialCalibrationReport {
        model: model.to_string(),
        band,
        violates_metrics: compute_polarity_metrics(&viol_pos, &viol_neg),
        compliant_metrics: compute_polarity_metrics(&comp_pos, &comp_neg),
        localization_hits,
        localization_total,
        cases: results,
        sweep,
        raw_scores: raw_scores.clone(),
    }
}

fn evaluate_sweep_band(
    results: &[CaseCalibrationResult],
    band: ThresholdBand,
) -> ThresholdSweepRow {
    let mut row = ThresholdSweepRow {
        band,
        violations_failed: 0,
        violations_escalated: 0,
        violations_cleared: 0,
        false_alarms_cleared: 0,
        false_alarms_escalated: 0,
        false_alarms_failed: 0,
    };

    for item in results {
        if item.origin != CaseOrigin::VetContested {
            continue;
        }
        let pred = classify_case_disposition(
            item.origin,
            CaseScorePair {
                compliant_score: item.compliant_score,
                effective_violates_score: item.effective_violates_score,
            },
            band,
        );
        match (item.expected_outcome, pred) {
            (ExpectedTrialOutcome::Violation, PredictedTrialDisposition::Failed) => {
                row.violations_failed += 1;
            }
            (ExpectedTrialOutcome::Violation, PredictedTrialDisposition::Escalated) => {
                row.violations_escalated += 1;
            }
            (ExpectedTrialOutcome::Violation, PredictedTrialDisposition::Cleared) => {
                row.violations_cleared += 1;
            }
            (ExpectedTrialOutcome::Cleared, PredictedTrialDisposition::Cleared) => {
                row.false_alarms_cleared += 1;
            }
            (ExpectedTrialOutcome::Cleared, PredictedTrialDisposition::Escalated) => {
                row.false_alarms_escalated += 1;
            }
            (ExpectedTrialOutcome::Cleared, PredictedTrialDisposition::Failed) => {
                row.false_alarms_failed += 1;
            }
            _ => {}
        }
    }

    row
}
