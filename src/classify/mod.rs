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

//! Core domain execution engine for the `classify` Caseload DAG stage
//! (`docs/architecture/nodes/classify.md`).

mod resolve;

use crate::caseload::{
    Caseload, CaseloadClassification, CaseloadIntake, DEFAULT_GOOGLE_DISCRIMINATOR_MODEL,
    DEFAULT_LOCAL_DISCRIMINATOR_MODEL, DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL,
    normalize_classification_score,
};
use crate::concurrency::execute_bounded_stage_work;
use crate::configure::is_discriminative_model;
use crate::discover::{
    DiscoverError, WorkspaceSnapshot, materialize_target_files, resolve_scannable_file_content,
};
use crate::policy::SemanticClassCatalog;
use crate::provider::{
    DEFAULT_GENERATION_TIMEOUT, DecisionBudgetProfile, DecisionRequest, ProviderError,
    StructuredModelProvider,
};
use resolve::resolve_pipeline_projection;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write as _};
use std::num::NonZeroUsize;
use std::path::Path;
use std::time::Duration;

pub use crate::caseload::DEFAULT_CLASSIFY_THRESHOLD;

/// Default maximum concurrent per-exhibit `classify` calls on cloud profiles.
pub const DEFAULT_CLASSIFY_MAX_CONCURRENT_CALLS: usize = 4;

/// Environment variable name for overriding `--classify-threshold`.
pub const ENV_CLASSIFY_THRESHOLD: &str = "CANON_CLERK_CLASSIFY_THRESHOLD";

/// Environment variable name for overriding `--classify-concurrency`.
pub const ENV_CLASSIFY_CONCURRENCY: &str = "CANON_CLERK_CLASSIFY_CONCURRENCY";

/// Domain input parameters for executing the `classify` pipeline stage.
#[derive(Debug, Clone, PartialEq)]
pub struct ClassifyOptions {
    /// Resolved discriminative `<provider>:<model>` specifier for `classify`.
    pub model: String,
    /// Semantic class decision threshold in `[0.0, 1.0]` (defaults to [`DEFAULT_CLASSIFY_THRESHOLD`]).
    pub threshold: f64,
    /// Maximum concurrent per-exhibit model calls (`>= 1`).
    pub concurrency: NonZeroUsize,
    /// Per-request timeout ceiling (defaults to [`DEFAULT_GENERATION_TIMEOUT`]).
    pub timeout: Duration,
    /// Optional standalone filter narrowing classification to specific canonical semantic class slugs.
    /// Empty means all built-in slugs in `canons/semantic-classes.yaml` (ignored in pipeline mode).
    pub semantic_classes: Vec<String>,
}

impl Default for ClassifyOptions {
    fn default() -> Self {
        Self {
            model: DEFAULT_GOOGLE_DISCRIMINATOR_MODEL.to_string(),
            threshold: DEFAULT_CLASSIFY_THRESHOLD,
            concurrency: NonZeroUsize::new(DEFAULT_CLASSIFY_MAX_CONCURRENT_CALLS)
                .unwrap_or(NonZeroUsize::MIN),
            timeout: DEFAULT_GENERATION_TIMEOUT,
            semantic_classes: Vec::new(),
        }
    }
}

/// Domain errors produced during `classify` execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClassifyError {
    /// Configured threshold is non-finite or outside `[0.0, 1.0]`.
    InvalidThreshold { detail: String },
    /// Requested `--classify-semantic-class` slug is not in `canons/semantic-classes.yaml`.
    UnknownSemanticClass {
        slug: String,
        suggestion: Option<String>,
    },
    /// Prerequisite `.intake` namespace is missing from the incoming `Caseload`.
    MissingIntake,
    /// Target file materialization failed in standalone mode.
    Discovery(DiscoverError),
    /// A generative model was configured on `classify` instead of a discriminative `Noul` model.
    UnsupportedGenerativeModel { specifier: String },
    /// Structured/decision model provider error.
    Provider(ProviderError),
}

impl fmt::Display for ClassifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidThreshold { detail } => {
                write!(
                    f,
                    "invalid classify threshold: {detail}\n  \
                     Hint: Pass `--classify-threshold <FLOAT>` in [0.0, 1.0] (e.g. `--classify-threshold 0.50`) or set `{ENV_CLASSIFY_THRESHOLD}`."
                )
            }
            Self::UnknownSemanticClass { slug, suggestion } => {
                write!(f, "unknown semantic-class '{slug}'")?;
                if let Some(s) = suggestion {
                    write!(f, ". Did you mean '{s}'?")?;
                }
                write!(
                    f,
                    "\n  Hint: Pass a canonical `<axis>:<slug>` from `canons/semantic-classes.yaml` via `--classify-semantic-class <SLUG>` (or omit it to score all built-in classes)."
                )
            }
            Self::MissingIntake => write!(
                f,
                "Semantic classification requires an underlying filing (`.intake` populated from target paths, diff, or `--caseload`).\n  \
                 Hint: Pass target file paths (`canon-clerk classify README.md`), pipe a diff (`--diff -`), or supply an upstream `--caseload <PATH|->` produced by `canon-clerk intake`."
            ),
            Self::Discovery(err) => write!(f, "{err}"),
            Self::UnsupportedGenerativeModel { specifier } => write!(
                f,
                "`classify` strictly requires a `Discriminator` model, but resolved `{specifier}` (Generator).\n  \
                 Hint: Pass `--classify-model <PROVIDER:MODEL>` (or set `CANON_CLERK_CLASSIFY_MODEL`) to a discriminator such as `{DEFAULT_GOOGLE_DISCRIMINATOR_MODEL}`, \
                 `{DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL}`, or `{DEFAULT_LOCAL_DISCRIMINATOR_MODEL}`."
            ),
            Self::Provider(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for ClassifyError {}

impl From<ProviderError> for ClassifyError {
    fn from(value: ProviderError) -> Self {
        Self::Provider(value)
    }
}

impl From<DiscoverError> for ClassifyError {
    fn from(value: DiscoverError) -> Self {
        Self::Discovery(value)
    }
}

fn validate_options(
    options: &ClassifyOptions,
    catalog: &SemanticClassCatalog,
) -> Result<f64, ClassifyError> {
    let threshold = normalize_classification_score(options.threshold)
        .map_err(|detail| ClassifyError::InvalidThreshold { detail })?;
    for slug in &options.semantic_classes {
        let trimmed = slug.trim();
        if !catalog.contains(trimmed) {
            return Err(ClassifyError::UnknownSemanticClass {
                slug: trimmed.to_string(),
                suggestion: catalog.suggest_slug(trimmed).map(str::to_string),
            });
        }
    }
    Ok(threshold)
}

fn truncate_to_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut out = String::with_capacity(max_chars.min(text.len()) + 32);
    for (idx, ch) in text.chars().enumerate() {
        if idx >= max_chars {
            break;
        }
        out.push(ch);
    }
    out.push_str("\n... [truncated]");
    out
}

struct ExhibitWorkItem {
    file_path: String,
    slugs: Vec<String>,
    content: String,
}

fn build_exhibit_state(item: &ExhibitWorkItem, max_state_chars: usize) -> String {
    let mut state = String::new();
    let _ = writeln!(state, "File Path: {}\n", item.file_path);
    state.push_str("File Content:\n");
    let remaining = max_state_chars.saturating_sub(state.chars().count());
    state.push_str(&truncate_to_chars(&item.content, remaining));
    state
}

fn build_noul_questions(
    slugs: &[String],
    catalog: &SemanticClassCatalog,
) -> Result<BTreeMap<String, String>, ClassifyError> {
    let mut questions = BTreeMap::new();
    for slug in slugs {
        let def = catalog
            .get(slug)
            .ok_or_else(|| ClassifyError::UnknownSemanticClass {
                slug: slug.clone(),
                suggestion: catalog.suggest_slug(slug).map(str::to_string),
            })?;
        let prompt = format!(
            "Question: Does the file in `state` clearly match `{slug}`?\n\
             - `{slug}`: {}\n\
             - Answer YES when the file clearly matches `{slug}`.\n\
             - Answer NO otherwise.",
            def.description
        );
        questions.insert(slug.clone(), prompt);
    }
    Ok(questions)
}

fn score_missing_exhibits(
    options: &ClassifyOptions,
    catalog: &SemanticClassCatalog,
    intake: &CaseloadIntake,
    workspace: &WorkspaceSnapshot,
    workspace_root: Option<&Path>,
    missing: &BTreeMap<String, Vec<String>>,
    provider: &dyn StructuredModelProvider,
) -> Result<BTreeMap<String, BTreeMap<String, f64>>, ClassifyError> {
    if missing.is_empty() {
        return Ok(BTreeMap::new());
    }
    if !is_discriminative_model(&options.model) {
        return Err(ClassifyError::UnsupportedGenerativeModel {
            specifier: options.model.clone(),
        });
    }

    let budget = DecisionBudgetProfile::for_model(&options.model);
    let mut work_items: Vec<ExhibitWorkItem> = Vec::new();
    for (file_path, slugs) in missing {
        if slugs.is_empty() {
            continue;
        }
        let Some(content) =
            resolve_scannable_file_content(file_path, intake, workspace, workspace_root)
        else {
            // Non-scannable (deleted, binary, missing): fail closed without invoking model.
            continue;
        };
        work_items.push(ExhibitWorkItem {
            file_path: file_path.clone(),
            slugs: slugs.clone(),
            content,
        });
    }

    let results: Vec<(String, BTreeMap<String, f64>)> = execute_bounded_stage_work(
        &work_items,
        options.concurrency.get(),
        provider,
        |_idx, item| {
            let state = build_exhibit_state(item, budget.max_state_chars);
            let questions = build_noul_questions(&item.slugs, catalog)?;
            let req = DecisionRequest {
                model_specifier: options.model.clone(),
                state,
                questions,
                timeout: options.timeout,
                call_label: Some(format!("classify {}", item.file_path)),
            };
            let resp = provider.evaluate_decisions(&req)?;
            let mut exhibit_scores = BTreeMap::new();
            for slug in &item.slugs {
                let raw = resp
                    .scores
                    .get(slug)
                    .copied()
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0);
                let normalized = normalize_classification_score(raw).unwrap_or(0.0);
                exhibit_scores.insert(slug.clone(), normalized);
            }
            Ok::<_, ClassifyError>((
                (item.file_path.clone(), exhibit_scores),
                item.file_path.clone(),
            ))
        },
    )?;

    Ok(results.into_iter().collect())
}

/// Computes the union of `(exhibit_path -> sorted deduplicated semantic class slugs)` demanded
/// by `caseload.discovery.pending_semantic_classes`.
#[must_use]
fn demanded_semantic_classes(caseload: &Caseload) -> BTreeMap<String, Vec<String>> {
    let mut per_exhibit: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    if let Some(discovery) = &caseload.discovery {
        for exhibit_map in discovery.pending_semantic_classes.values() {
            for (exhibit, slugs) in exhibit_map {
                per_exhibit
                    .entry(exhibit.clone())
                    .or_default()
                    .extend(slugs.iter().cloned());
            }
        }
    }
    per_exhibit
        .into_iter()
        .map(|(exhibit, slugs)| (exhibit, slugs.into_iter().collect()))
        .collect()
}

/// Returns `true` when `caseload` has unresolved `semantic-class:` pairs from `discover`.
#[must_use]
pub(crate) fn needs_pipeline_classification(caseload: &Caseload) -> bool {
    caseload
        .discovery
        .as_ref()
        .is_some_and(|d| !d.pending_semantic_classes.is_empty())
}

fn compute_missing(
    demanded: &BTreeMap<String, Vec<String>>,
    existing_scores: &BTreeMap<String, BTreeMap<String, f64>>,
) -> BTreeMap<String, Vec<String>> {
    let mut missing = BTreeMap::new();
    for (exhibit, slugs) in demanded {
        let missing_slugs: Vec<String> = slugs
            .iter()
            .filter(|slug| {
                !existing_scores
                    .get(exhibit)
                    .is_some_and(|m| m.contains_key(*slug))
            })
            .cloned()
            .collect();
        if !missing_slugs.is_empty() {
            missing.insert(exhibit.clone(), missing_slugs);
        }
    }
    missing
}

/// Executes the `classify` stage in either pipeline mode (when `.discovery` is present) or
/// standalone mode (when `.discovery` is absent, scoring all built-in classes or `options.semantic_classes`).
///
/// # Errors
///
/// Returns [`ClassifyError`] on invalid options, missing `.intake`, standalone target file
/// discovery/materialization failures ([`ClassifyError::Discovery`]), generative model
/// misconfiguration, or provider failures.
pub fn execute_classify(
    options: &ClassifyOptions,
    caseload: Caseload,
    workspace: &WorkspaceSnapshot,
    workspace_root: Option<&Path>,
    provider: &dyn StructuredModelProvider,
) -> Result<Caseload, ClassifyError> {
    execute_classify_with_catalog(
        options,
        SemanticClassCatalog::embedded(),
        caseload,
        workspace,
        workspace_root,
        provider,
    )
}

/// Executes the `classify` stage against an explicit [`SemanticClassCatalog`] (enabling
/// out-of-band calibration sweeps over candidate `semantic-classes.yaml` catalogs).
///
/// # Errors
///
/// Returns [`ClassifyError`] on invalid options, missing `.intake`, standalone target file
/// discovery/materialization failures ([`ClassifyError::Discovery`]), generative model
/// misconfiguration, or provider failures.
pub fn execute_classify_with_catalog(
    options: &ClassifyOptions,
    catalog: &SemanticClassCatalog,
    caseload: Caseload,
    workspace: &WorkspaceSnapshot,
    workspace_root: Option<&Path>,
    provider: &dyn StructuredModelProvider,
) -> Result<Caseload, ClassifyError> {
    let threshold = validate_options(options, catalog)?;
    let Some(intake) = caseload.intake.clone() else {
        return Err(ClassifyError::MissingIntake);
    };

    if let Some(discovery) = caseload.discovery.clone() {
        // Pipeline mode: lazy skip when no candidate canon has pending semantic-class pairs.
        if discovery.pending_semantic_classes.is_empty() {
            return Ok(caseload);
        }

        let demanded = demanded_semantic_classes(&caseload);
        let mut merged_scores = caseload
            .classification
            .as_ref()
            .map(|c| c.scores.clone())
            .unwrap_or_default();
        let missing = compute_missing(&demanded, &merged_scores);
        let newly_scored = score_missing_exhibits(
            options,
            catalog,
            &intake,
            workspace,
            workspace_root,
            &missing,
            provider,
        )?;
        for (exhibit, scores) in newly_scored {
            merged_scores.entry(exhibit).or_default().extend(scores);
        }

        let projection = resolve_pipeline_projection(
            &intake,
            &discovery,
            workspace,
            workspace_root,
            &merged_scores,
            threshold,
        );
        let classification = CaseloadClassification {
            threshold,
            scores: merged_scores,
            candidate_canons: Some(projection.candidate_canons),
            active_exhibits: Some(projection.active_exhibits),
            triggers_join: Some(projection.triggers_join),
        };
        return Ok(caseload.with_classification(classification));
    }

    // Standalone mode: score materialized target files across full catalog vocabulary (or filtered slugs).
    let target_files = materialize_target_files(&intake, workspace)?;
    let slugs: Vec<String> = if options.semantic_classes.is_empty() {
        catalog.slugs().map(str::to_string).collect()
    } else {
        let dedup: BTreeSet<String> = options
            .semantic_classes
            .iter()
            .map(|s| s.trim().to_string())
            .collect();
        dedup.into_iter().collect()
    };

    let demanded: BTreeMap<String, Vec<String>> = target_files
        .into_iter()
        .map(|file| (file, slugs.clone()))
        .collect();
    let mut merged_scores = caseload
        .classification
        .as_ref()
        .map(|c| c.scores.clone())
        .unwrap_or_default();
    let missing = compute_missing(&demanded, &merged_scores);
    let newly_scored = score_missing_exhibits(
        options,
        catalog,
        &intake,
        workspace,
        workspace_root,
        &missing,
        provider,
    )?;
    for (exhibit, scores) in newly_scored {
        merged_scores.entry(exhibit).or_default().extend(scores);
    }

    Ok(caseload.with_classification(CaseloadClassification::standalone(threshold, merged_scores)))
}
