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

//! Options and domain errors for the `classify` Caseload DAG stage.

use crate::caseload::{
    DEFAULT_CLASSIFY_THRESHOLD, DEFAULT_GOOGLE_DISCRIMINATOR_MODEL,
    DEFAULT_LOCAL_DISCRIMINATOR_MODEL, DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL,
};
use crate::discover::DiscoverError;
use crate::policy::{PolicyError, WorkspaceSemanticClassRegistry};
use crate::provider::{DEFAULT_GENERATION_TIMEOUT, ProviderError};
use std::fmt;
use std::num::NonZeroUsize;
use std::time::Duration;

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
    /// Empty means all visible slugs per target (ignored in pipeline mode).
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
    /// Requested `--classify-semantic-class` slug is not in the visible semantic-class catalog(s).
    UnknownSemanticClass {
        slug: String,
        suggestion: Option<String>,
        defined_in_other_scopes: Vec<String>,
    },
    /// Prerequisite `.intake` namespace is missing from the incoming `Caseload`.
    MissingIntake,
    /// Workspace `<scope>/.canons/semantic-classes.yaml` catalog failed validation (exit code `2`).
    Policy(PolicyError),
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
            Self::UnknownSemanticClass {
                slug,
                suggestion,
                defined_in_other_scopes,
            } => {
                write!(f, "unknown semantic-class '{slug}'")?;
                if let Some(s) = suggestion {
                    write!(f, ". Did you mean '{s}'?")?;
                }
                if !defined_in_other_scopes.is_empty() {
                    let joined = defined_in_other_scopes
                        .iter()
                        .map(|p| format!("'{p}'"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    write!(
                        f,
                        "\n  Note: '{slug}' is defined in {joined}, which is not visible from the target scope(s)."
                    )?;
                }
                write!(
                    f,
                    "\n  Hint: Pass a canonical `<axis>:<slug>` from `canons/semantic-classes.yaml` or a visible `<scope>/.canons/semantic-classes.yaml` via `--classify-semantic-class <SLUG>` (or omit it to score all visible classes)."
                )
            }
            Self::MissingIntake => write!(
                f,
                "Semantic classification requires an underlying filing (`.intake` populated from target paths, diff, or `--caseload`).\n  \
                 Hint: Pass target file paths (`canon-clerk classify README.md`), pipe a diff (`--diff -`), or supply an upstream `--caseload <PATH|->` produced by `canon-clerk intake`."
            ),
            Self::Policy(err) => write!(f, "{err}"),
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

impl From<PolicyError> for ClassifyError {
    fn from(value: PolicyError) -> Self {
        Self::Policy(value)
    }
}

pub(super) fn unknown_semantic_class_error(
    slug: &str,
    suggestion: Option<&str>,
    registry: &WorkspaceSemanticClassRegistry,
) -> ClassifyError {
    let defined_in_other_scopes = registry
        .defining_files_for_slug(slug)
        .map(|files| {
            files
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    ClassifyError::UnknownSemanticClass {
        slug: slug.to_string(),
        suggestion: suggestion.map(str::to_string),
        defined_in_other_scopes,
    }
}
