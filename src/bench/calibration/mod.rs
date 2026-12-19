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

//! Golden labeled calibration harness and empirical metrics for `canon-clerk classify`
//! semantic-class catalogs (`canons/semantic-classes.yaml`).

mod metrics;

pub use metrics::{
    CalibrationReport, ConfusionPair, ExhibitMisclassification, SlugCalibrationMetrics,
    compute_auroc, compute_calibration_report, render_calibration_markdown,
};

use crate::caseload::{Caseload, CaseloadIntake};
use crate::classify::{ClassifyError, ClassifyOptions, execute_classify_with_catalog};
use crate::discover::WorkspaceSnapshot;
use crate::policy::SemanticClassCatalog;
use crate::provider::StructuredModelProvider;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Default repository-relative path to the golden semantic-class calibration manifest.
pub const DEFAULT_CALIBRATION_MANIFEST_PATH: &str =
    "tests/fixtures/classify-calibration/manifest.yaml";

/// Single labeled exhibit entry in a calibration manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalibrationExhibit {
    /// Repository-relative path to read the exhibit bytes from disk.
    pub path: String,
    /// Optional realistic repository path presented to `classify` as `File Path:`.
    /// Defaults to `path` when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub virtual_path: Option<String>,
    /// Ground-truth positive canonical `<axis>:<slug>` labels for this exhibit.
    #[serde(default)]
    pub labels: Vec<String>,
    /// Optional human-readable rationale for why this exhibit is in the golden set.
    /// When omitted (`None`), no rationale is recorded and the field is omitted from
    /// serialization; it is purely informational metadata unused during classification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

impl CalibrationExhibit {
    /// Returns the effective POSIX exhibit path passed to `classify` (`virtual_path` or `path`).
    #[must_use]
    pub fn effective_path(&self) -> &str {
        self.virtual_path.as_deref().unwrap_or(&self.path)
    }
}

/// Top-level golden calibration manifest (`tests/fixtures/classify-calibration/manifest.yaml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalibrationManifest {
    /// Ordered list of labeled exhibits.
    pub exhibits: Vec<CalibrationExhibit>,
}

/// Error returned while loading or executing semantic-class calibration.
#[derive(Debug)]
pub enum CalibrationError {
    /// Failed to read a manifest, catalog, or exhibit file from disk.
    Io { path: PathBuf, source: io::Error },
    /// Manifest YAML failed to parse or violated structural invariants.
    InvalidManifest { detail: String },
    /// Underlying `classify` stage execution failed.
    Classify(ClassifyError),
}

impl fmt::Display for CalibrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(f, "failed to read '{}': {source}", path.display())
            }
            Self::InvalidManifest { detail } => {
                write!(f, "invalid calibration manifest: {detail}")
            }
            Self::Classify(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for CalibrationError {}

impl From<ClassifyError> for CalibrationError {
    fn from(value: ClassifyError) -> Self {
        Self::Classify(value)
    }
}

impl CalibrationManifest {
    /// Parses and validates a YAML calibration manifest.
    ///
    /// # Errors
    ///
    /// Returns [`CalibrationError::InvalidManifest`] if YAML is malformed, `exhibits` is empty,
    /// or duplicate effective paths are declared.
    pub fn parse(yaml: &str) -> Result<Self, CalibrationError> {
        let manifest: Self =
            serde_yaml::from_str(yaml).map_err(|err| CalibrationError::InvalidManifest {
                detail: err.to_string(),
            })?;
        if manifest.exhibits.is_empty() {
            return Err(CalibrationError::InvalidManifest {
                detail: "manifest must declare at least one exhibit".to_string(),
            });
        }
        let mut seen = BTreeSet::new();
        for exhibit in &manifest.exhibits {
            if exhibit.path.trim().is_empty() {
                return Err(CalibrationError::InvalidManifest {
                    detail: "exhibit `path` must be non-empty".to_string(),
                });
            }
            let effective = exhibit.effective_path().to_string();
            if effective.trim().is_empty() {
                return Err(CalibrationError::InvalidManifest {
                    detail: format!("exhibit '{}' has empty virtual_path", exhibit.path),
                });
            }
            if !seen.insert(effective.clone()) {
                return Err(CalibrationError::InvalidManifest {
                    detail: format!("duplicate effective exhibit path '{effective}'"),
                });
            }
        }
        Ok(manifest)
    }

    /// Loads a calibration manifest from `manifest_path`.
    ///
    /// # Errors
    ///
    /// Returns [`CalibrationError::Io`] or [`CalibrationError::InvalidManifest`].
    pub fn load(manifest_path: &Path) -> Result<Self, CalibrationError> {
        let raw = fs::read_to_string(manifest_path).map_err(|source| CalibrationError::Io {
            path: manifest_path.to_path_buf(),
            source,
        })?;
        Self::parse(&raw)
    }

    /// Materializes all exhibits in this manifest from `repo_root` into an in-memory
    /// [`WorkspaceSnapshot`] keyed by each exhibit's `effective_path`.
    ///
    /// # Errors
    ///
    /// Returns [`CalibrationError::Io`] if any referenced exhibit file cannot be read as UTF-8.
    pub fn load_workspace(&self, repo_root: &Path) -> Result<WorkspaceSnapshot, CalibrationError> {
        let mut workspace = WorkspaceSnapshot::new();
        for exhibit in &self.exhibits {
            let disk_path = repo_root.join(&exhibit.path);
            let content =
                fs::read_to_string(&disk_path).map_err(|source| CalibrationError::Io {
                    path: disk_path,
                    source,
                })?;
            workspace = workspace.with_file_content(exhibit.effective_path(), content);
        }
        Ok(workspace)
    }
}

/// Executes live or hermetic `classify` calibration over `manifest` using `catalog` and `provider`.
///
/// # Errors
///
/// Returns [`CalibrationError`] if exhibits cannot be read or `classify` fails.
pub fn execute_classify_calibration(
    manifest: &CalibrationManifest,
    catalog: &SemanticClassCatalog,
    options: &ClassifyOptions,
    workspace: &WorkspaceSnapshot,
    provider: &dyn StructuredModelProvider,
) -> Result<CalibrationReport, CalibrationError> {
    let target_paths: Vec<String> = manifest
        .exhibits
        .iter()
        .map(|ex| ex.effective_path().to_string())
        .collect();
    let intake = CaseloadIntake {
        target_paths,
        ..CaseloadIntake::default()
    };
    let caseload = Caseload::new().with_intake(intake);
    let classified =
        execute_classify_with_catalog(options, catalog, caseload, workspace, None, provider)?;
    let scores = classified
        .classification
        .map(|c| c.scores)
        .unwrap_or_default();

    let evaluated_slugs: Vec<String> = if options.semantic_classes.is_empty() {
        catalog.slugs().map(str::to_string).collect()
    } else {
        options.semantic_classes.clone()
    };

    Ok(compute_calibration_report(
        manifest,
        &evaluated_slugs,
        &scores,
        options.threshold,
        &options.model,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{
        DecisionRequest, DecisionResponse, GenerationRequest, GenerationResponse, ProviderError,
        TokenUsage,
    };
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    struct MockCalibrationProvider {
        scores_by_file: BTreeMap<String, BTreeMap<String, f64>>,
    }

    impl StructuredModelProvider for MockCalibrationProvider {
        fn generate_structured(
            &self,
            request: &GenerationRequest,
        ) -> Result<GenerationResponse, ProviderError> {
            Err(ProviderError::MalformedResponse {
                model_specifier: request.model_specifier.clone(),
                reason: "mock calibration provider only supports evaluate_decisions".to_string(),
            })
        }

        fn evaluate_decisions(
            &self,
            request: &DecisionRequest,
        ) -> Result<DecisionResponse, ProviderError> {
            let mut out = BTreeMap::new();
            for key in request.questions.keys() {
                let mut score = 0.0;
                for (file, file_scores) in &self.scores_by_file {
                    if request.state.contains(&format!("File Path: {file}\n")) {
                        score = file_scores.get(key).copied().unwrap_or(0.0);
                        break;
                    }
                }
                out.insert(key.clone(), score);
            }
            Ok(DecisionResponse {
                scores: out,
                resolved_model: request.model_specifier.clone(),
                usage: TokenUsage::default(),
                latency: std::time::Duration::from_millis(1),
            })
        }
    }

    mod golden_manifest {
        use super::*;

        #[test]
        fn golden_manifest_loads_and_all_exhibit_files_exist() {
            let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            let manifest_path = repo_root.join(DEFAULT_CALIBRATION_MANIFEST_PATH);
            let manifest =
                CalibrationManifest::load(&manifest_path).expect("golden manifest must parse");
            assert!(
                manifest.exhibits.len() >= 30,
                "expected at least 30 golden exhibits, found {}",
                manifest.exhibits.len()
            );
            let workspace = manifest
                .load_workspace(&repo_root)
                .expect("all golden exhibit files must exist and be readable UTF-8");
            assert_eq!(workspace.file_contents.len(), manifest.exhibits.len());

            let catalog = SemanticClassCatalog::embedded();
            let mut counts: BTreeMap<&str, usize> = catalog.slugs().map(|s| (s, 0)).collect();
            for exhibit in &manifest.exhibits {
                for label in &exhibit.labels {
                    assert!(
                        catalog.contains(label),
                        "golden exhibit '{}' references unknown semantic-class '{label}'",
                        exhibit.path
                    );
                    if let Some(c) = counts.get_mut(label.as_str()) {
                        *c += 1;
                    }
                }
            }
            for (slug, count) in counts {
                assert!(
                    count >= 2,
                    "embedded semantic-class '{slug}' must have at least 2 positive golden exhibits (found {count})"
                );
            }
        }
    }

    mod metrics_and_reporting {
        use super::*;

        #[test]
        fn auroc_handles_perfect_inverted_and_tied_scores() {
            assert_eq!(compute_auroc(&[0.9, 0.8], &[0.2, 0.1]), Some(1.0));
            assert_eq!(compute_auroc(&[0.1, 0.2], &[0.8, 0.9]), Some(0.0));
            assert_eq!(compute_auroc(&[0.5], &[0.5]), Some(0.5));
            assert_eq!(compute_auroc(&[], &[0.5]), None);
        }

        #[test]
        fn calibration_report_computes_metrics_and_confusion_pairs() {
            let manifest = CalibrationManifest::parse(
                r#"
exhibits:
  - path: a.md
    labels: [doc:spec]
  - path: b.md
    labels: [doc:policy]
  - path: c.rs
    labels: []
"#,
            )
            .expect("manifest");

            let mut scores = BTreeMap::new();
            scores.insert(
                "a.md".to_string(),
                BTreeMap::from([
                    ("doc:spec".to_string(), 0.90),
                    ("doc:policy".to_string(), 0.10),
                ]),
            );
            scores.insert(
                "b.md".to_string(),
                BTreeMap::from([
                    ("doc:spec".to_string(), 0.70),
                    ("doc:policy".to_string(), 0.85),
                ]),
            );
            scores.insert(
                "c.rs".to_string(),
                BTreeMap::from([
                    ("doc:spec".to_string(), 0.05),
                    ("doc:policy".to_string(), 0.05),
                ]),
            );

            let slugs = vec!["doc:policy".to_string(), "doc:spec".to_string()];
            let report = compute_calibration_report(&manifest, &slugs, &scores, 0.50, "mock:disc");
            assert_eq!(report.confusion_pairs.len(), 1);
            assert_eq!(report.confusion_pairs[0].true_slug, "doc:policy");
            assert_eq!(report.confusion_pairs[0].predicted_slug, "doc:spec");
            assert_eq!(report.confusion_pairs[0].bleed_count, 1);
            assert_eq!(report.misclassifications.len(), 1);
            assert_eq!(report.misclassifications[0].exhibit_path, "b.md");
            let md = render_calibration_markdown(&report);
            assert!(md.contains("Top Cross-Slug Confusion Pairs"));
        }
    }

    mod calibration_execution {
        use super::*;

        #[test]
        fn execute_classify_calibration_runs_hermetically_with_custom_catalog() {
            let catalog = SemanticClassCatalog::parse(
                r#"
semantic-classes:
  doc:spec: "Normative technical specification."
"#,
            )
            .expect("catalog");
            let manifest = CalibrationManifest::parse(
                r#"
exhibits:
  - path: raw/spec.md
    virtual_path: SPEC.md
    labels: [doc:spec]
  - path: raw/code.rs
    virtual_path: src/lib.rs
    labels: []
"#,
            )
            .expect("manifest");
            let workspace = WorkspaceSnapshot::new()
                .with_file_content("SPEC.md", "# Formal Spec")
                .with_file_content("src/lib.rs", "pub fn hi() {}");
            let provider = MockCalibrationProvider {
                scores_by_file: BTreeMap::from([
                    (
                        "SPEC.md".to_string(),
                        BTreeMap::from([("doc:spec".to_string(), 0.95)]),
                    ),
                    (
                        "src/lib.rs".to_string(),
                        BTreeMap::from([("doc:spec".to_string(), 0.05)]),
                    ),
                ]),
            };
            let opts = ClassifyOptions::default();
            let report =
                execute_classify_calibration(&manifest, &catalog, &opts, &workspace, &provider)
                    .expect("calibration run");
            assert!((report.macro_f1 - 1.0).abs() < f64::EPSILON);
            assert_eq!(report.macro_auroc, Some(1.0));
            assert!(report.misclassifications.is_empty());
        }
    }
}
