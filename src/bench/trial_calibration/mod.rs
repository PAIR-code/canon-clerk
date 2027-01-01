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

//! Golden labeled calibration harness for `trial` stage routing, polarity, and sub-span localization
//! (#802, #783).

mod metrics;
mod render;
mod tiler;

#[cfg(test)]
use metrics::PredictedTrialDisposition;
use metrics::{CaseRawScores, SpanScore};
pub(crate) use metrics::{ThresholdBand, TrialCalibrationReport, compute_trial_calibration_report};
pub(crate) use render::render_trial_calibration_markdown;
use tiler::LineRange;

use crate::embedded::{find_extended_canon, find_standard_canon};
use crate::provider::{DecisionModelProvider, DecisionRequest, ProviderError};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tiler::{render_fenced_diff_exhibit, tile_diff_subspans};

/// Default repository-relative path to the golden `trial` calibration manifest.
pub(crate) const DEFAULT_TRIAL_CALIBRATION_MANIFEST_PATH: &str =
    "tests/fixtures/trial-calibration/manifest.yaml";

/// Default affirmative `compliant` threshold for `trial` calibration routing.
pub(crate) const DEFAULT_TRIAL_CLEAR_THRESHOLD: f64 = 0.85;

/// Default affirmative `violates` threshold for `trial` calibration routing.
pub(crate) const DEFAULT_TRIAL_FAIL_THRESHOLD: f64 = 0.80;

/// Default per-case decision model request timeout for `trial` calibration.
pub(crate) const DEFAULT_TRIAL_CALIBRATION_TIMEOUT: Duration = Duration::from_secs(60);

const WHOLE_COMPLIANT_KEY: &str = "compliant";
const WHOLE_VIOLATES_KEY: &str = "violates";

/// Ground-truth expected routing outcome for a golden `trial` calibration case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ExpectedTrialOutcome {
    Violation,
    Cleared,
    Escalated,
}

/// Upstream funnel origin of a golden `trial` calibration case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CaseOrigin {
    VetContested,
    DismissEscalated,
}

/// Single labeled `(canon, exhibit)` case in a `trial` calibration manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TrialCalibrationCase {
    /// Unique stable identifier for this calibration case.
    pub id: String,
    /// Canonical embedded canon reference (`standard:<domain>/<stem>` or `extended:<domain>/<stem>`).
    pub canon: String,
    /// Repository-relative path to the unified diff fixture file on disk.
    pub fixture_path: String,
    /// Realistic repository path presented to the decision model.
    pub virtual_path: String,
    /// Ground-truth expected outcome.
    pub expected_outcome: ExpectedTrialOutcome,
    /// Upstream funnel origin (`vet_contested` or `dismiss_escalated`).
    pub origin: CaseOrigin,
    /// Inclusive 1-based start line of the ground-truth violation (`None` for non-violations).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_start_line: Option<usize>,
    /// Inclusive 1-based end line of the ground-truth violation (`None` for non-violations).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_end_line: Option<usize>,
    /// Optional human-readable provenance note; omitted from serialization when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

impl TrialCalibrationCase {
    /// Returns the ground-truth [`LineRange`] when both start and end line coordinates are present,
    /// or `None` for non-localized or non-violating cases.
    #[must_use]
    pub(crate) fn expected_range(&self) -> Option<LineRange> {
        match (self.expected_start_line, self.expected_end_line) {
            (Some(start_line), Some(end_line)) => Some(LineRange {
                start_line,
                end_line,
            }),
            _ => None,
        }
    }
}

/// Top-level golden `trial` calibration manifest (`tests/fixtures/trial-calibration/manifest.yaml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TrialCalibrationManifest {
    /// Ordered list of labeled `(canon, exhibit)` calibration cases.
    pub cases: Vec<TrialCalibrationCase>,
}

/// Narrow execution options for `execute_trial_calibration`.
#[derive(Debug, Clone)]
pub(crate) struct TrialCalibrationOptions {
    /// Canonical provider-prefixed decision model specifier (e.g. `"google:gemini-decision-2"`).
    pub model: String,
    /// Threshold band applied to produce the primary routing breakdown.
    pub band: ThresholdBand,
    /// Per-case decision model request timeout.
    pub timeout: Duration,
}

/// Error returned while loading or executing `trial` calibration.
#[derive(Debug)]
pub(crate) enum TrialCalibrationError {
    /// Failed to read a manifest or fixture diff file from disk.
    Io { path: PathBuf, source: io::Error },
    /// Manifest YAML failed to parse or violated structural invariants.
    InvalidManifest { detail: String },
    /// Referenced canon ID was not found in embedded `standard:*` or `extended:*` registries.
    UnknownCanon { case_id: String, canon: String },
    /// Underlying decision model provider returned an error.
    Provider(ProviderError),
}

impl fmt::Display for TrialCalibrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(f, "failed to read '{}': {source}", path.display())
            }
            Self::InvalidManifest { detail } => {
                write!(f, "invalid trial calibration manifest: {detail}")
            }
            Self::UnknownCanon { case_id, canon } => {
                write!(
                    f,
                    "case '{case_id}' references unknown embedded canon '{canon}'"
                )
            }
            Self::Provider(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for TrialCalibrationError {}

impl From<ProviderError> for TrialCalibrationError {
    fn from(value: ProviderError) -> Self {
        Self::Provider(value)
    }
}

impl TrialCalibrationManifest {
    /// Parses and validates a YAML `trial` calibration manifest.
    ///
    /// # Errors
    ///
    /// Returns [`TrialCalibrationError::InvalidManifest`] if YAML is malformed, `cases` is empty,
    /// duplicate case IDs appear, or a line range has `start_line == 0` or `end_line < start_line`.
    pub(crate) fn parse(yaml: &str) -> Result<Self, TrialCalibrationError> {
        let manifest: Self =
            serde_yaml::from_str(yaml).map_err(|err| TrialCalibrationError::InvalidManifest {
                detail: err.to_string(),
            })?;
        if manifest.cases.is_empty() {
            return Err(TrialCalibrationError::InvalidManifest {
                detail: "manifest must declare at least one case".to_string(),
            });
        }
        let mut seen_ids = BTreeSet::new();
        for case in &manifest.cases {
            if case.id.trim().is_empty() {
                return Err(TrialCalibrationError::InvalidManifest {
                    detail: "case `id` must be non-empty".to_string(),
                });
            }
            if !seen_ids.insert(case.id.clone()) {
                return Err(TrialCalibrationError::InvalidManifest {
                    detail: format!("duplicate case id '{}'", case.id),
                });
            }
            if let Some(range) = case.expected_range()
                && (range.start_line == 0 || range.end_line < range.start_line)
            {
                return Err(TrialCalibrationError::InvalidManifest {
                    detail: format!(
                        "case '{}' has invalid line range {}..{}",
                        case.id, range.start_line, range.end_line
                    ),
                });
            }
        }
        Ok(manifest)
    }

    /// Loads and validates a YAML `trial` calibration manifest from disk.
    ///
    /// # Errors
    ///
    /// Returns [`TrialCalibrationError::Io`] if the file cannot be read, or
    /// [`TrialCalibrationError::InvalidManifest`] if validation fails.
    pub(crate) fn load(path: &Path) -> Result<Self, TrialCalibrationError> {
        let raw = fs::read_to_string(path).map_err(|source| TrialCalibrationError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::parse(&raw)
    }
}

fn resolve_canon_markdown(
    case: &TrialCalibrationCase,
    repo_root: &Path,
) -> Result<String, TrialCalibrationError> {
    if let Some(entry) = find_standard_canon(&case.canon) {
        return Ok(entry.raw_markdown.to_string());
    }
    if let Some(entry) = find_extended_canon(&case.canon) {
        return Ok(entry.raw_markdown.to_string());
    }
    let candidate_path = repo_root.join(&case.canon);
    if candidate_path.is_file() {
        return fs::read_to_string(&candidate_path).map_err(|source| TrialCalibrationError::Io {
            path: candidate_path,
            source,
        });
    }
    Err(TrialCalibrationError::UnknownCanon {
        case_id: case.id.clone(),
        canon: case.canon.clone(),
    })
}

struct TrialRequestInput<'a> {
    case: &'a TrialCalibrationCase,
    canon_markdown: &'a str,
    patch: &'a str,
}

fn build_trial_calibration_request(
    input: &TrialRequestInput<'_>,
    options: &TrialCalibrationOptions,
) -> (DecisionRequest, Vec<tiler::SubSpanCandidate>) {
    let case = input.case;
    let spans = tile_diff_subspans(input.patch);
    let rendered_exhibit = render_fenced_diff_exhibit(&case.virtual_path, &spans);
    let state = format!(
        "## Governing Canon Statute (`{}`)\n\n{}\n\n## Admitted Diff Exhibit\n\n{}",
        case.canon, input.canon_markdown, rendered_exhibit
    );

    let mut questions = BTreeMap::new();
    questions.insert(
        WHOLE_COMPLIANT_KEY.to_string(),
        format!(
            "Evaluate the Admitted Diff Exhibit `{}` strictly against the Governing Canon \
             Statute's Normative Invariant (`What`).\n\
             Question: Does `{}` directly comply with the Governing Canon Statute's Normative Invariant?\n\
             - Answer YES if the exhibit directly satisfies the Normative Invariant.\n\
             - Answer NO if a concrete violation of the Normative Invariant is present.",
            case.virtual_path, case.virtual_path
        ),
    );
    questions.insert(
        WHOLE_VIOLATES_KEY.to_string(),
        format!(
            "Evaluate the Admitted Diff Exhibit `{}` strictly against the Governing Canon \
             Statute's Normative Invariant (`What`).\n\
             Question: Does `{}` contain a concrete violation of the Governing Canon Statute's Normative Invariant?\n\
             - Answer YES if a concrete violation of the Normative Invariant is clearly present.\n\
             - Answer NO if the exhibit complies or does not clearly violate the Normative Invariant.",
            case.virtual_path, case.virtual_path
        ),
    );

    for span in &spans {
        questions.insert(
            format!("span_compliant:{}", span.span_id),
            format!(
                "Evaluate ONLY `[SPAN {}]` (`{}` L{}..L{}) against the Governing Canon Statute's \
                 Normative Invariant (`What`).\n\
                 Question: Does `[SPAN {}]` directly comply with the Normative Invariant?\n\
                 - Answer YES if `[SPAN {}]` complies.\n\
                 - Answer NO if `[SPAN {}]` contains a violation.",
                span.span_id,
                case.virtual_path,
                span.range.start_line,
                span.range.end_line,
                span.span_id,
                span.span_id,
                span.span_id,
            ),
        );
        questions.insert(
            format!("span_violates:{}", span.span_id),
            format!(
                "Evaluate ONLY `[SPAN {}]` (`{}` L{}..L{}) against the Governing Canon Statute's \
                 Normative Invariant (`What`).\n\
                 Question: Does `[SPAN {}]` contain a concrete violation of the Normative Invariant?\n\
                 - Answer YES if `[SPAN {}]` clearly violates the Normative Invariant.\n\
                 - Answer NO if `[SPAN {}]` complies or does not clearly violate the Normative Invariant.",
                span.span_id,
                case.virtual_path,
                span.range.start_line,
                span.range.end_line,
                span.span_id,
                span.span_id,
                span.span_id,
            ),
        );
    }

    let request = DecisionRequest {
        model_specifier: options.model.clone(),
        state,
        questions,
        timeout: options.timeout,
        call_label: Some(format!("trial_cal:{}", case.id)),
    };
    (request, spans)
}

/// Evaluates every case in `manifest` through the supplied `provider` and produces a
/// [`TrialCalibrationReport`].
///
/// # Errors
///
/// Returns [`TrialCalibrationError`] if any fixture file cannot be read, any referenced canon is
/// unknown, or the decision provider fails.
pub(crate) fn execute_trial_calibration(
    manifest: &TrialCalibrationManifest,
    repo_root: &Path,
    options: &TrialCalibrationOptions,
    provider: &dyn DecisionModelProvider,
) -> Result<TrialCalibrationReport, TrialCalibrationError> {
    let mut raw_scores = BTreeMap::new();
    let mut resolved_model = options.model.clone();

    for case in &manifest.cases {
        let canon_markdown = resolve_canon_markdown(case, repo_root)?;
        let diff_path = repo_root.join(&case.fixture_path);
        let patch = fs::read_to_string(&diff_path).map_err(|source| TrialCalibrationError::Io {
            path: diff_path,
            source,
        })?;
        let request_input = TrialRequestInput {
            case,
            canon_markdown: &canon_markdown,
            patch: &patch,
        };
        let (request, spans) = build_trial_calibration_request(&request_input, options);
        let response = provider.evaluate_decisions(&request)?;
        if !response.resolved_model.is_empty() {
            resolved_model = response.resolved_model.clone();
        }

        let compliant_score = response
            .scores
            .get(WHOLE_COMPLIANT_KEY)
            .copied()
            .unwrap_or(0.5);
        let violates_score = response
            .scores
            .get(WHOLE_VIOLATES_KEY)
            .copied()
            .unwrap_or(0.5);

        let mut span_scores: Vec<SpanScore> = spans
            .into_iter()
            .map(|span| SpanScore {
                compliant_score: response
                    .scores
                    .get(&format!("span_compliant:{}", span.span_id))
                    .copied()
                    .unwrap_or(compliant_score),
                violates_score: response
                    .scores
                    .get(&format!("span_violates:{}", span.span_id))
                    .copied()
                    .unwrap_or(violates_score),
                span_id: span.span_id,
                range: span.range,
            })
            .collect();
        span_scores.sort_by_key(|s| (s.range.start_line, s.range.end_line));

        raw_scores.insert(
            case.id.clone(),
            CaseRawScores {
                compliant_score,
                violates_score,
                span_scores,
            },
        );
    }

    Ok(compute_trial_calibration_report(
        manifest,
        &raw_scores,
        options.band,
        &resolved_model,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{DecisionResponse, TokenUsage};
    use std::path::Path;

    struct FixedScoreDecisionProvider {
        compliant_score: f64,
        violates_score: f64,
    }

    impl DecisionModelProvider for FixedScoreDecisionProvider {
        fn evaluate_decisions(
            &self,
            request: &DecisionRequest,
        ) -> Result<DecisionResponse, ProviderError> {
            let mut scores = BTreeMap::new();
            for key in request.questions.keys() {
                let score = if key.contains("violates") {
                    self.violates_score
                } else {
                    self.compliant_score
                };
                scores.insert(key.clone(), score);
            }
            Ok(DecisionResponse {
                scores,
                resolved_model: "stub:decision-test".to_string(),
                latency: Duration::from_millis(1),
                usage: TokenUsage::default(),
            })
        }
    }

    fn default_test_options() -> TrialCalibrationOptions {
        TrialCalibrationOptions {
            model: "stub:decision-test".to_string(),
            band: ThresholdBand {
                clear_threshold: DEFAULT_TRIAL_CLEAR_THRESHOLD,
                fail_threshold: DEFAULT_TRIAL_FAIL_THRESHOLD,
            },
            timeout: DEFAULT_TRIAL_CALIBRATION_TIMEOUT,
        }
    }

    fn create_synthetic_fixture(
        origin: CaseOrigin,
    ) -> (tempfile::TempDir, TrialCalibrationManifest) {
        let dir = tempfile::tempdir().expect("managed temp dir must be created");
        let canon_rel = "synthetic.canon.md";
        let canon_md = "# Synthetic Test Canon\n\n## What\n\nSynthetic invariant for unit tests.\n";
        fs::write(dir.path().join(canon_rel), canon_md)
            .expect("synthetic canon fixture must write");
        let diff_rel = "synthetic.diff";
        let patch = "@@ -1,2 +1,5 @@\n fn existing() {}\n+\n+pub fn added() {\n+    // synthetic line\n+}\n";
        fs::write(dir.path().join(diff_rel), patch).expect("synthetic diff fixture must write");
        let manifest = TrialCalibrationManifest {
            cases: vec![TrialCalibrationCase {
                id: "synthetic-case".to_string(),
                canon: canon_rel.to_string(),
                fixture_path: diff_rel.to_string(),
                virtual_path: "src/synthetic.rs".to_string(),
                expected_outcome: ExpectedTrialOutcome::Violation,
                origin,
                expected_start_line: Some(3),
                expected_end_line: Some(5),
                notes: None,
            }],
        };
        (dir, manifest)
    }

    mod golden_manifest {
        use super::*;

        #[test]
        fn golden_manifest_executes_all_embedded_canons_and_covers_expected_ranges() {
            let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"));
            let manifest_path = repo_root.join(DEFAULT_TRIAL_CALIBRATION_MANIFEST_PATH);
            let manifest = TrialCalibrationManifest::load(&manifest_path)
                .expect("golden trial-calibration manifest must load cleanly");

            assert!(
                !manifest.cases.is_empty(),
                "golden manifest must contain labeled cases"
            );

            let provider = FixedScoreDecisionProvider {
                compliant_score: 0.12,
                violates_score: 0.88,
            };
            let report =
                execute_trial_calibration(&manifest, repo_root, &default_test_options(), &provider)
                    .expect("every golden case must resolve its embedded canon and diff fixture");

            assert_eq!(report.cases.len(), manifest.cases.len());
            for case in &manifest.cases {
                let raw = report
                    .raw_scores
                    .get(&case.id)
                    .unwrap_or_else(|| panic!("missing raw scores for case '{}'", case.id));
                assert!(
                    !raw.span_scores.is_empty(),
                    "case '{}' fixture '{}' must produce at least one tiled span",
                    case.id,
                    case.fixture_path
                );
                if case.expected_outcome == ExpectedTrialOutcome::Violation {
                    let expected = case.expected_range().unwrap_or_else(|| {
                        panic!(
                            "violation case '{}' must declare expected line range",
                            case.id
                        )
                    });
                    assert!(
                        raw.span_scores.iter().any(|s| s.range.overlaps(expected)),
                        "violation case '{}' expected range {:?} must overlap at least one tiled span",
                        case.id,
                        expected
                    );
                }
            }
        }
    }

    mod disposition_routing {
        use super::*;

        fn route_single_case(
            origin: CaseOrigin,
            provider: FixedScoreDecisionProvider,
        ) -> PredictedTrialDisposition {
            let (dir, manifest) = create_synthetic_fixture(origin);
            let report = execute_trial_calibration(
                &manifest,
                dir.path(),
                &default_test_options(),
                &provider,
            )
            .expect("single-case trial calibration must succeed");
            report.cases[0].predicted
        }

        #[test]
        fn affirmative_polarity_routing_and_dismiss_escalation_passthrough() {
            assert_eq!(
                route_single_case(
                    CaseOrigin::VetContested,
                    FixedScoreDecisionProvider {
                        compliant_score: 0.15,
                        violates_score: 0.85,
                    },
                ),
                PredictedTrialDisposition::Failed
            );
            assert_eq!(
                route_single_case(
                    CaseOrigin::VetContested,
                    FixedScoreDecisionProvider {
                        compliant_score: 0.90,
                        violates_score: 0.10,
                    },
                ),
                PredictedTrialDisposition::Cleared
            );
            assert_eq!(
                route_single_case(
                    CaseOrigin::VetContested,
                    FixedScoreDecisionProvider {
                        compliant_score: 0.50,
                        violates_score: 0.50,
                    },
                ),
                PredictedTrialDisposition::Escalated
            );
            assert_eq!(
                route_single_case(
                    CaseOrigin::VetContested,
                    FixedScoreDecisionProvider {
                        compliant_score: 0.90,
                        violates_score: 0.90,
                    },
                ),
                PredictedTrialDisposition::Escalated
            );
            assert_eq!(
                route_single_case(
                    CaseOrigin::DismissEscalated,
                    FixedScoreDecisionProvider {
                        compliant_score: 0.99,
                        violates_score: 0.01,
                    },
                ),
                PredictedTrialDisposition::Escalated
            );
        }
    }

    mod calibration_execution {
        use super::*;

        #[test]
        fn execute_trial_calibration_renders_markdown_report_and_sweep() {
            let (dir, manifest) = create_synthetic_fixture(CaseOrigin::VetContested);
            let provider = FixedScoreDecisionProvider {
                compliant_score: 0.12,
                violates_score: 0.88,
            };
            let report = execute_trial_calibration(
                &manifest,
                dir.path(),
                &default_test_options(),
                &provider,
            )
            .expect("stubbed trial calibration must succeed");
            assert_eq!(report.cases.len(), manifest.cases.len());
            assert!(!report.sweep.is_empty());
            let markdown = render_trial_calibration_markdown(&report);
            assert!(markdown.contains("Trial Stage Golden Calibration Report"));
        }
    }
}
