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

//! Quantitative separation metrics, cross-slug confusion analysis, and Markdown rendering
//! for semantic-class golden calibration reports.

use super::CalibrationManifest;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// Per-slug quantitative calibration metrics at a given decision threshold.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlugCalibrationMetrics {
    pub slug: String,
    pub positives: usize,
    pub negatives: usize,
    pub tp: usize,
    pub fp: usize,
    pub tn: usize,
    pub fn_count: usize,
    pub precision: f64,
    pub recall: f64,
    pub f1: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auroc: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mean_pos: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mean_neg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub margin: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_pos: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_neg: Option<f64>,
}

/// Directional cross-slug false-positive bleed from `true_slug` into `predicted_slug`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConfusionPair {
    pub true_slug: String,
    pub predicted_slug: String,
    pub bleed_count: usize,
    pub eligible_positives: usize,
    pub mean_bleed_score: f64,
}

/// Single exhibit with at least one false positive or false negative at `threshold`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExhibitMisclassification {
    pub exhibit_path: String,
    pub false_positives: Vec<(String, f64)>,
    pub false_negatives: Vec<(String, f64)>,
}

/// Complete empirical calibration report across all evaluated slugs and exhibits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalibrationReport {
    pub model: String,
    pub threshold: f64,
    pub exhibit_count: usize,
    pub slug_count: usize,
    pub macro_f1: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub macro_auroc: Option<f64>,
    pub per_slug: Vec<SlugCalibrationMetrics>,
    pub confusion_pairs: Vec<ConfusionPair>,
    pub misclassifications: Vec<ExhibitMisclassification>,
    pub scores: BTreeMap<String, BTreeMap<String, f64>>,
}

/// Computes exact Mann-Whitney U AUROC (with 0.5 tie credit) for `pos_scores` vs `neg_scores`.
///
/// Returns `None` when either `pos_scores` or `neg_scores` is empty, as AUROC is undefined
/// without both positive and negative samples.
#[must_use]
pub fn compute_auroc(pos_scores: &[f64], neg_scores: &[f64]) -> Option<f64> {
    if pos_scores.is_empty() || neg_scores.is_empty() {
        return None;
    }
    let mut wins = 0.0_f64;
    for &p in pos_scores {
        for &n in neg_scores {
            if p > n {
                wins += 1.0;
            } else if (p - n).abs() <= f64::EPSILON {
                wins += 0.5;
            }
        }
    }
    let total_pairs = (pos_scores.len() * neg_scores.len()) as f64;
    Some(wins / total_pairs)
}

fn compute_slug_metrics(
    slug: &str,
    exhibit_labels: &[(&str, BTreeSet<&str>)],
    scores: &BTreeMap<String, BTreeMap<String, f64>>,
    threshold: f64,
) -> SlugCalibrationMetrics {
    let mut pos_scores = Vec::new();
    let mut neg_scores = Vec::new();
    let (mut tp, mut fp, mut tn, mut fn_count) = (0usize, 0usize, 0usize, 0usize);

    for (path, labels) in exhibit_labels {
        let score = scores
            .get(*path)
            .and_then(|m| m.get(slug))
            .copied()
            .unwrap_or(0.0);
        let is_pos = labels.contains(slug);
        let predicted = score >= threshold;
        match (is_pos, predicted) {
            (true, true) => {
                tp += 1;
                pos_scores.push(score);
            }
            (true, false) => {
                fn_count += 1;
                pos_scores.push(score);
            }
            (false, true) => {
                fp += 1;
                neg_scores.push(score);
            }
            (false, false) => {
                tn += 1;
                neg_scores.push(score);
            }
        }
    }

    let precision = if tp + fp == 0 {
        1.0
    } else {
        tp as f64 / (tp + fp) as f64
    };
    let recall = if tp + fn_count == 0 {
        1.0
    } else {
        tp as f64 / (tp + fn_count) as f64
    };
    let f1 = if precision + recall == 0.0 {
        0.0
    } else {
        2.0 * precision * recall / (precision + recall)
    };
    let auroc = compute_auroc(&pos_scores, &neg_scores);
    let mean_pos =
        (!pos_scores.is_empty()).then(|| pos_scores.iter().sum::<f64>() / pos_scores.len() as f64);
    let mean_neg =
        (!neg_scores.is_empty()).then(|| neg_scores.iter().sum::<f64>() / neg_scores.len() as f64);
    let margin = mean_pos.zip(mean_neg).map(|(p, n)| p - n);
    let min_pos = pos_scores.iter().copied().reduce(f64::min);
    let max_neg = neg_scores.iter().copied().reduce(f64::max);

    SlugCalibrationMetrics {
        slug: slug.to_string(),
        positives: pos_scores.len(),
        negatives: neg_scores.len(),
        tp,
        fp,
        tn,
        fn_count,
        precision,
        recall,
        f1,
        auroc,
        mean_pos,
        mean_neg,
        margin,
        min_pos,
        max_neg,
    }
}

fn compute_confusion_pairs(
    slugs: &[String],
    exhibit_labels: &[(&str, BTreeSet<&str>)],
    scores: &BTreeMap<String, BTreeMap<String, f64>>,
    threshold: f64,
) -> Vec<ConfusionPair> {
    let mut confusion_pairs = Vec::new();
    for true_slug in slugs {
        for pred_slug in slugs {
            if true_slug == pred_slug {
                continue;
            }
            let (mut eligible, mut bleed_count, mut bleed_sum) = (0usize, 0usize, 0.0_f64);
            for (path, labels) in exhibit_labels {
                if labels.contains(true_slug.as_str()) && !labels.contains(pred_slug.as_str()) {
                    eligible += 1;
                    let score = scores
                        .get(*path)
                        .and_then(|m| m.get(pred_slug))
                        .copied()
                        .unwrap_or(0.0);
                    if score >= threshold {
                        bleed_count += 1;
                        bleed_sum += score;
                    }
                }
            }
            if bleed_count > 0 {
                confusion_pairs.push(ConfusionPair {
                    true_slug: true_slug.clone(),
                    predicted_slug: pred_slug.clone(),
                    bleed_count,
                    eligible_positives: eligible,
                    mean_bleed_score: bleed_sum / bleed_count as f64,
                });
            }
        }
    }
    confusion_pairs.sort_by(|a, b| {
        b.bleed_count
            .cmp(&a.bleed_count)
            .then_with(|| {
                b.mean_bleed_score
                    .partial_cmp(&a.mean_bleed_score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| a.true_slug.cmp(&b.true_slug))
            .then_with(|| a.predicted_slug.cmp(&b.predicted_slug))
    });
    confusion_pairs
}

fn compute_misclassifications(
    slugs: &[String],
    exhibit_labels: &[(&str, BTreeSet<&str>)],
    scores: &BTreeMap<String, BTreeMap<String, f64>>,
    threshold: f64,
) -> Vec<ExhibitMisclassification> {
    let mut misclassifications = Vec::new();
    for (path, labels) in exhibit_labels {
        let mut false_positives = Vec::new();
        let mut false_negatives = Vec::new();
        for slug in slugs {
            let score = scores
                .get(*path)
                .and_then(|m| m.get(slug))
                .copied()
                .unwrap_or(0.0);
            let is_pos = labels.contains(slug.as_str());
            let predicted = score >= threshold;
            if !is_pos && predicted {
                false_positives.push((slug.clone(), score));
            } else if is_pos && !predicted {
                false_negatives.push((slug.clone(), score));
            }
        }
        if !false_positives.is_empty() || !false_negatives.is_empty() {
            misclassifications.push(ExhibitMisclassification {
                exhibit_path: (*path).to_string(),
                false_positives,
                false_negatives,
            });
        }
    }
    misclassifications.sort_by(|a, b| a.exhibit_path.cmp(&b.exhibit_path));
    misclassifications
}

/// Computes per-slug metrics, cross-slug confusion pairs, and misclassifications from raw scores.
///
/// Output ordering guarantees:
/// - `per_slug` is sorted lexicographically by `slug`.
/// - `confusion_pairs` is sorted descending by `bleed_count`, then descending by
///   `mean_bleed_score`, then lexicographically by `(true_slug, predicted_slug)`.
/// - `misclassifications` is sorted lexicographically by `exhibit_path`.
#[must_use]
pub fn compute_calibration_report(
    manifest: &CalibrationManifest,
    evaluated_slugs: &[String],
    scores: &BTreeMap<String, BTreeMap<String, f64>>,
    threshold: f64,
    model: &str,
) -> CalibrationReport {
    let mut slugs: Vec<String> = evaluated_slugs.to_vec();
    slugs.sort();
    slugs.dedup();

    let exhibit_labels: Vec<(&str, BTreeSet<&str>)> = manifest
        .exhibits
        .iter()
        .map(|ex| {
            let set = ex.labels.iter().map(String::as_str).collect();
            (ex.effective_path(), set)
        })
        .collect();

    let per_slug: Vec<SlugCalibrationMetrics> = slugs
        .iter()
        .map(|slug| compute_slug_metrics(slug, &exhibit_labels, scores, threshold))
        .collect();
    let confusion_pairs = compute_confusion_pairs(&slugs, &exhibit_labels, scores, threshold);
    let misclassifications = compute_misclassifications(&slugs, &exhibit_labels, scores, threshold);

    let scored_slugs: Vec<&SlugCalibrationMetrics> =
        per_slug.iter().filter(|m| m.positives > 0).collect();
    let macro_f1 = if scored_slugs.is_empty() {
        0.0
    } else {
        scored_slugs.iter().map(|m| m.f1).sum::<f64>() / scored_slugs.len() as f64
    };
    let aurocs: Vec<f64> = per_slug.iter().filter_map(|m| m.auroc).collect();
    let macro_auroc =
        (!aurocs.is_empty()).then(|| aurocs.iter().sum::<f64>() / aurocs.len() as f64);

    CalibrationReport {
        model: model.to_string(),
        threshold,
        exhibit_count: manifest.exhibits.len(),
        slug_count: slugs.len(),
        macro_f1,
        macro_auroc,
        per_slug,
        confusion_pairs,
        misclassifications,
        scores: scores.clone(),
    }
}

/// Renders a [`CalibrationReport`] as a concise Markdown diagnostic report.
#[must_use]
pub fn render_calibration_markdown(report: &CalibrationReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Semantic-Class Calibration Report\n");
    let _ = writeln!(
        out,
        "- **Model:** `{}` | **Threshold:** `{:.2}` | **Exhibits:** {} | **Slugs:** {}",
        report.model, report.threshold, report.exhibit_count, report.slug_count
    );
    let auroc_str = report
        .macro_auroc
        .map_or_else(|| "n/a".to_string(), |v| format!("{v:.3}"));
    let _ = writeln!(
        out,
        "- **Macro F1:** `{:.3}` | **Macro AUROC:** `{auroc_str}` | **Exhibits w/ Errors:** {}\n",
        report.macro_f1,
        report.misclassifications.len()
    );

    let _ = writeln!(
        out,
        "| Slug | Pos | Neg | TP | FP | FN | Prec | Rec | F1 | AUROC | Mean+ | Mean- | Margin | Min+ | Max- |"
    );
    let _ = writeln!(
        out,
        "| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
    );
    for m in &report.per_slug {
        let fmt2 = |v: Option<f64>| v.map_or_else(|| "—".to_string(), |x| format!("{x:.2}"));
        let fmt3 = |v: Option<f64>| v.map_or_else(|| "—".to_string(), |x| format!("{x:.3}"));
        let _ = writeln!(
            out,
            "| `{}` | {} | {} | {} | {} | {} | {:.2} | {:.2} | {:.2} | {} | {} | {} | {} | {} | {} |",
            m.slug,
            m.positives,
            m.negatives,
            m.tp,
            m.fp,
            m.fn_count,
            m.precision,
            m.recall,
            m.f1,
            fmt3(m.auroc),
            fmt2(m.mean_pos),
            fmt2(m.mean_neg),
            fmt2(m.margin),
            fmt2(m.min_pos),
            fmt2(m.max_neg),
        );
    }

    if !report.confusion_pairs.is_empty() {
        let _ = writeln!(out, "\n## Top Cross-Slug Confusion Pairs\n");
        let _ = writeln!(
            out,
            "| True Slug | Bleeds Into | Bleed / Eligible | Mean Bleed Score |"
        );
        let _ = writeln!(out, "| :--- | :--- | ---: | ---: |");
        for pair in report.confusion_pairs.iter().take(15) {
            let _ = writeln!(
                out,
                "| `{}` | `{}` | {} / {} | {:.2} |",
                pair.true_slug,
                pair.predicted_slug,
                pair.bleed_count,
                pair.eligible_positives,
                pair.mean_bleed_score
            );
        }
    }

    if !report.misclassifications.is_empty() {
        let _ = writeln!(out, "\n## Misclassified Exhibits\n");
        for item in &report.misclassifications {
            let fps: Vec<String> = item
                .false_positives
                .iter()
                .map(|(s, v)| format!("+{s} ({v:.2})"))
                .collect();
            let fns: Vec<String> = item
                .false_negatives
                .iter()
                .map(|(s, v)| format!("-{s} ({v:.2})"))
                .collect();
            let mut parts = Vec::new();
            if !fps.is_empty() {
                parts.push(format!("FP: {}", fps.join(", ")));
            }
            if !fns.is_empty() {
                parts.push(format!("FN: {}", fns.join(", ")));
            }
            let _ = writeln!(out, "- `{}` — {}", item.exhibit_path, parts.join(" | "));
        }
    }

    out
}
