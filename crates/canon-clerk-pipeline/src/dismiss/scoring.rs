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

//! Pure 3-way per-exhibit and per-case dismissal algebra (`docs/architecture/nodes/dismiss.md` §4.3).

use super::DismissError;
use super::prompts::{
    CLAIMS_EXCEPTION_QUESTION_KEY, CONSTRUCT_PRESENT_QUESTION_KEY, DIFF_AFFECTED_QUESTION_KEYS,
    exception_claimed_question_key, exception_satisfied_question_key,
    file_claims_exception_question_key, file_construct_present_question_key,
    file_diff_affected_question_keys, file_exception_claimed_question_key,
    file_exception_satisfied_question_key,
};
use crate::caseload::{
    DismissalReason, ExceptionClauseScores, ExhibitDismissalAssessment, ExhibitDisposition,
};
use crate::provider::ProviderError;
use crate::vet::slices::VettingExhibitSlice;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy)]
pub(super) struct DismissThresholds {
    pub(super) construct_present: f64,
    pub(super) diff_triggered: f64,
    pub(super) exception_claim: f64,
    pub(super) exception_satisfied: f64,
}

#[derive(Debug, Clone)]
pub(super) struct UnitDismissScores {
    pub(super) construct_present: f64,
    pub(super) diff_triggered: Option<f64>,
    pub(super) generic_exception_claim: f64,
    pub(super) clauses: Vec<ExceptionClauseScores>,
}

impl UnitDismissScores {
    pub(super) fn effective_exception_claim(&self) -> f64 {
        self.clauses
            .iter()
            .map(|c| c.claimed_score)
            .fold(self.generic_exception_claim, f64::max)
    }

    pub(super) fn best_exception_satisfied(&self) -> Option<(usize, f64)> {
        let mut best: Option<(usize, f64)> = None;
        for clause in &self.clauses {
            match best {
                None => best = Some((clause.clause_index, clause.satisfied_score)),
                Some((_, best_score)) if clause.satisfied_score > best_score => {
                    best = Some((clause.clause_index, clause.satisfied_score));
                }
                _ => {}
            }
        }
        best
    }
}

pub(super) struct DismissSliceEvaluation {
    pub(super) whole: UnitDismissScores,
    pub(super) whole_disposition: ExhibitDisposition,
    pub(super) whole_dismissal_reason: Option<DismissalReason>,
    pub(super) whole_matched_clause: Option<usize>,
    pub(super) exhibits: BTreeMap<String, ExhibitDismissalAssessment>,
    pub(super) model: String,
}

/// Evaluates the 3-way disposition for a single unit (file exhibit or metadata-only case).
pub(super) fn classify_unit(
    unit: &UnitDismissScores,
    thresholds: DismissThresholds,
) -> (ExhibitDisposition, Option<DismissalReason>, Option<usize>) {
    // Positive-existence detector (`governed_construct_present`) uses `< construct_present`
    // rather than an inverted double-negative question to clear vacuously absent exhibits.
    if unit.construct_present < thresholds.construct_present {
        return (
            ExhibitDisposition::Dismissed,
            Some(DismissalReason::ConstructAbsent),
            None,
        );
    }

    if let Some((clause_index, score)) = unit.best_exception_satisfied()
        && score >= thresholds.exception_satisfied
    {
        return (
            ExhibitDisposition::Dismissed,
            Some(DismissalReason::SanctionedException),
            Some(clause_index + 1),
        );
    }

    // Empirical calibration demonstrates that max-pooling three atomic positive-existence
    // diff-affected detectors (`construct_added_or_modified_by_diff`,
    // `construct_removed_by_diff`, `companion_obligation_triggered_by_diff`) and gating
    // `diff_unaffected` dismissal on `< diff_triggered` yields cleaner score separation than
    // an inverted `diff_unaffected` double-negative prompt.
    if unit
        .diff_triggered
        .is_some_and(|score| score < thresholds.diff_triggered)
    {
        return (
            ExhibitDisposition::Dismissed,
            Some(DismissalReason::DiffUnaffected),
            None,
        );
    }

    if unit.effective_exception_claim() >= thresholds.exception_claim {
        return (ExhibitDisposition::Escalated, None, None);
    }

    (ExhibitDisposition::Retained, None, None)
}

pub(super) fn score_dismiss_slice(
    slice: &VettingExhibitSlice,
    exception_count: usize,
    whole: UnitDismissScores,
    scores: &BTreeMap<String, f64>,
    thresholds: DismissThresholds,
    model: String,
) -> DismissSliceEvaluation {
    let mut exhibits = BTreeMap::new();
    for file_path in &slice.file_paths {
        let construct_present = scores
            .get(&file_construct_present_question_key(file_path))
            .copied()
            .unwrap_or(whole.construct_present);
        let diff_triggered = file_diff_affected_question_keys(file_path)
            .into_iter()
            .filter_map(|key| scores.get(&key).copied())
            .reduce(f64::max)
            .or(whole.diff_triggered);
        let generic_exception_claim = scores
            .get(&file_claims_exception_question_key(file_path))
            .copied()
            .unwrap_or(whole.generic_exception_claim);

        let mut clauses = Vec::with_capacity(exception_count);
        for idx in 0..exception_count {
            let claimed_score = scores
                .get(&file_exception_claimed_question_key(idx, file_path))
                .copied()
                .or_else(|| whole.clauses.get(idx).map(|c| c.claimed_score))
                .unwrap_or(0.0);
            let satisfied_score = scores
                .get(&file_exception_satisfied_question_key(idx, file_path))
                .copied()
                .or_else(|| whole.clauses.get(idx).map(|c| c.satisfied_score))
                .unwrap_or(0.0);
            clauses.push(ExceptionClauseScores {
                clause_index: idx,
                claimed_score,
                satisfied_score,
            });
        }

        let file_unit = UnitDismissScores {
            construct_present,
            diff_triggered,
            generic_exception_claim,
            clauses,
        };
        let (disposition, dismissal_reason, matched_exception_clause) =
            classify_unit(&file_unit, thresholds);
        let effective_claim = file_unit.effective_exception_claim();
        let best_satisfied = file_unit.best_exception_satisfied().map(|(_, s)| s);

        exhibits.insert(
            file_path.clone(),
            ExhibitDismissalAssessment {
                disposition,
                dismissal_reason,
                matched_exception_clause,
                construct_present_score: Some(file_unit.construct_present),
                diff_triggered_score: file_unit.diff_triggered,
                exception_claim_score: Some(effective_claim),
                exception_satisfied_score: best_satisfied,
                exception_clauses: file_unit.clauses,
            },
        );
    }

    let (whole_disposition, whole_dismissal_reason, whole_matched_clause) =
        classify_unit(&whole, thresholds);

    DismissSliceEvaluation {
        whole,
        whole_disposition,
        whole_dismissal_reason,
        whole_matched_clause,
        exhibits,
        model,
    }
}

#[derive(Clone, Copy)]
pub(super) struct WholeScoreContext<'a> {
    pub(super) canon_ref: &'a str,
    pub(super) model: &'a str,
}

pub(super) fn extract_whole_scores(
    all_scores: &BTreeMap<String, f64>,
    exception_count: usize,
    is_diff_filing: bool,
    ctx: WholeScoreContext<'_>,
) -> Result<UnitDismissScores, DismissError> {
    let missing = |desc: &str| {
        DismissError::Provider(ProviderError::SchemaDecode {
            model_specifier: ctx.model.to_string(),
            message: format!(
                "missing {desc} `noul` score for active case `{}`",
                ctx.canon_ref
            ),
        })
    };

    let construct_present = all_scores
        .get(CONSTRUCT_PRESENT_QUESTION_KEY)
        .copied()
        .ok_or_else(|| missing("governed-construct-present"))?;
    let generic_exception_claim = all_scores
        .get(CLAIMS_EXCEPTION_QUESTION_KEY)
        .copied()
        .ok_or_else(|| missing("claims-exception"))?;
    let diff_triggered = if is_diff_filing {
        let mut max_score: Option<f64> = None;
        for key in DIFF_AFFECTED_QUESTION_KEYS {
            let score = all_scores
                .get(key)
                .copied()
                .ok_or_else(|| missing(&format!("diff-affected `{key}`")))?;
            max_score = Some(max_score.map_or(score, |prev| prev.max(score)));
        }
        max_score
    } else {
        None
    };

    let mut clauses = Vec::with_capacity(exception_count);
    for idx in 0..exception_count {
        let claimed_key = exception_claimed_question_key(idx);
        let satisfied_key = exception_satisfied_question_key(idx);
        let claimed_score = all_scores
            .get(&claimed_key)
            .copied()
            .ok_or_else(|| missing(&format!("exception-claimed `{claimed_key}`")))?;
        let satisfied_score = all_scores
            .get(&satisfied_key)
            .copied()
            .ok_or_else(|| missing(&format!("exception-satisfied `{satisfied_key}`")))?;
        clauses.push(ExceptionClauseScores {
            clause_index: idx,
            claimed_score,
            satisfied_score,
        });
    }

    Ok(UnitDismissScores {
        construct_present,
        diff_triggered,
        generic_exception_claim,
        clauses,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dismiss::prompts::{
        COMPANION_OBLIGATION_TRIGGERED_BY_DIFF_KEY, CONSTRUCT_ADDED_OR_MODIFIED_BY_DIFF_KEY,
        CONSTRUCT_REMOVED_BY_DIFF_KEY, file_companion_obligation_triggered_by_diff_key,
        file_construct_added_or_modified_by_diff_key, file_construct_removed_by_diff_key,
    };

    fn sample_thresholds() -> DismissThresholds {
        DismissThresholds {
            construct_present: 0.20,
            diff_triggered: 0.20,
            exception_claim: 0.50,
            exception_satisfied: 0.80,
        }
    }

    fn base_whole_scores(add_mod: f64, removed: f64, companion: f64) -> BTreeMap<String, f64> {
        BTreeMap::from([
            (CONSTRUCT_PRESENT_QUESTION_KEY.to_string(), 0.90),
            (CLAIMS_EXCEPTION_QUESTION_KEY.to_string(), 0.05),
            (CONSTRUCT_ADDED_OR_MODIFIED_BY_DIFF_KEY.to_string(), add_mod),
            (CONSTRUCT_REMOVED_BY_DIFF_KEY.to_string(), removed),
            (
                COMPANION_OBLIGATION_TRIGGERED_BY_DIFF_KEY.to_string(),
                companion,
            ),
        ])
    }

    mod diff_affected_max_pooling {
        use super::*;

        #[test]
        fn test_extract_whole_scores_max_pools_across_all_three_diff_nouls() {
            let ctx = WholeScoreContext {
                canon_ref: ".canons/rule.canon.md",
                model: "test-model",
            };

            let cases = [
                (0.82, 0.05, 0.04, 0.82),
                (0.06, 0.77, 0.03, 0.77),
                (0.04, 0.02, 0.91, 0.91),
            ];
            for (add_mod, removed, companion, expected) in cases {
                let scores = base_whole_scores(add_mod, removed, companion);
                let unit =
                    extract_whole_scores(&scores, 0, true, ctx).expect("whole scores extract");
                assert_eq!(unit.diff_triggered, Some(expected));
            }
        }

        #[test]
        fn test_extract_whole_scores_requires_all_diff_nouls_on_diff_filing() {
            let ctx = WholeScoreContext {
                canon_ref: ".canons/rule.canon.md",
                model: "test-model",
            };
            for missing_key in DIFF_AFFECTED_QUESTION_KEYS {
                let mut scores = base_whole_scores(0.80, 0.10, 0.10);
                scores.remove(missing_key);
                let err = extract_whole_scores(&scores, 0, true, ctx)
                    .expect_err("missing diff-affected noul must fail");
                assert!(err.to_string().contains(missing_key));
            }
        }

        #[test]
        fn test_score_dismiss_slice_max_pools_per_file_diff_nouls_and_gates_dismissal() {
            let slice = VettingExhibitSlice {
                state: "diff".to_string(),
                file_paths: vec![
                    "src/added.rs".to_string(),
                    "src/removed.rs".to_string(),
                    "src/companion.rs".to_string(),
                    "src/untouched.rs".to_string(),
                ],
                spans: Vec::new(),
            };
            let mut scores = base_whole_scores(0.85, 0.75, 0.90);
            for (path, add_mod, removed, companion) in [
                ("src/added.rs", 0.85, 0.05, 0.03),
                ("src/removed.rs", 0.04, 0.75, 0.02),
                ("src/companion.rs", 0.03, 0.02, 0.90),
                ("src/untouched.rs", 0.08, 0.05, 0.04),
            ] {
                scores.insert(file_construct_present_question_key(path), 0.90);
                scores.insert(file_claims_exception_question_key(path), 0.05);
                scores.insert(file_construct_added_or_modified_by_diff_key(path), add_mod);
                scores.insert(file_construct_removed_by_diff_key(path), removed);
                scores.insert(
                    file_companion_obligation_triggered_by_diff_key(path),
                    companion,
                );
            }

            let whole = extract_whole_scores(
                &scores,
                0,
                true,
                WholeScoreContext {
                    canon_ref: ".canons/rule.canon.md",
                    model: "test-model",
                },
            )
            .expect("whole scores extract");
            let eval = score_dismiss_slice(
                &slice,
                0,
                whole,
                &scores,
                sample_thresholds(),
                "test-model".to_string(),
            );

            assert_eq!(
                eval.exhibits["src/added.rs"].disposition,
                ExhibitDisposition::Retained
            );
            assert_eq!(
                eval.exhibits["src/added.rs"].diff_triggered_score,
                Some(0.85)
            );
            assert_eq!(
                eval.exhibits["src/removed.rs"].disposition,
                ExhibitDisposition::Retained
            );
            assert_eq!(
                eval.exhibits["src/removed.rs"].diff_triggered_score,
                Some(0.75)
            );
            assert_eq!(
                eval.exhibits["src/companion.rs"].disposition,
                ExhibitDisposition::Retained
            );
            assert_eq!(
                eval.exhibits["src/companion.rs"].diff_triggered_score,
                Some(0.90)
            );
            assert_eq!(
                eval.exhibits["src/untouched.rs"].disposition,
                ExhibitDisposition::Dismissed
            );
            assert_eq!(
                eval.exhibits["src/untouched.rs"].dismissal_reason,
                Some(DismissalReason::DiffUnaffected)
            );
            assert_eq!(
                eval.exhibits["src/untouched.rs"].diff_triggered_score,
                Some(0.08)
            );
        }
    }
}
