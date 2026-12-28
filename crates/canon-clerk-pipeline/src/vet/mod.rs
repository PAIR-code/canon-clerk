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

//! Core domain execution engine for the `vet` Caseload DAG stage (`docs/architecture/nodes/vet.md`).

pub(crate) mod decision;
pub(crate) mod exhibit_prep;
mod prompts;
mod revet;
mod scoring;
pub(crate) mod slices;
mod summary;

use crate::canon::Canon;
use crate::caseload::{
    Caseload, CaseloadDiscovery, CaseloadIntake, CaseloadVetting,
    DEFAULT_GOOGLE_DISCRIMINATOR_MODEL, DEFAULT_LOCAL_DISCRIMINATOR_MODEL,
    DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL, ExhibitAssessment, normalize_vetting_score,
};
use crate::configure::is_discriminative_model;
use crate::discover::WorkspaceSnapshot;
use crate::provider::{
    DEFAULT_GENERATION_TIMEOUT, DecisionBudgetProfile, ProviderError, StructuredModelProvider,
    default_concurrency_for_model,
};
use crate::spans::DEFAULT_DIFF_HEAD_LINES;
use slices::{DiscriminativeCasePlan, build_discriminative_case_plan};
use std::fmt;
use std::time::Duration;

/// Default high-confidence prima facie direct-compliance threshold for `vet` (`docs/architecture/nodes/vet.md` §3).
pub const DEFAULT_VET_THRESHOLD: f64 = 0.80;

/// Default context-enriched re-vet promotion threshold for `vet` (`docs/architecture/nodes/vet.md` §3).
pub const DEFAULT_VET_EVIDENCE_SUFFICIENT_THRESHOLD: f64 = 0.50;

/// Default maximum concurrent in-flight per-case vetting calls during `vet`.
pub const DEFAULT_VET_MAX_CONCURRENT_CALLS: usize = 4;

/// Environment variable name for overriding `--vet-threshold` (`docs/architecture/nodes/vet.md` §5).
pub const ENV_VET_THRESHOLD: &str = "CANON_CLERK_VET_THRESHOLD";

/// Environment variable name for overriding `--vet-concurrency` (`docs/architecture/nodes/vet.md` §5).
pub const ENV_VET_CONCURRENCY: &str = "CANON_CLERK_VET_CONCURRENCY";

/// Domain input parameters for executing the `vet` pipeline stage.
#[derive(Debug, Clone, PartialEq)]
pub struct VetOptions {
    /// Resolved discriminative `<provider>:<model>` specifier for `vet` (defaults to [`DEFAULT_GOOGLE_DISCRIMINATOR_MODEL`]).
    pub model: String,
    /// Prima facie direct-compliance score threshold in `[0.0, 1.0]` (defaults to [`DEFAULT_VET_THRESHOLD`]).
    pub threshold: f64,
    /// Discriminative context-enriched re-vet promotion threshold in `[0.0, 1.0]` (defaults to [`DEFAULT_VET_EVIDENCE_SUFFICIENT_THRESHOLD`]).
    pub evidence_sufficient_threshold: f64,
    /// Per-request timeout ceiling (defaults to [`DEFAULT_GENERATION_TIMEOUT`]).
    pub timeout: Duration,
    /// Optional maximum concurrent in-flight per-case vetting calls (`>= 1`; defaults to [`DEFAULT_VET_MAX_CONCURRENT_CALLS`]).
    pub max_concurrent_calls: Option<usize>,
    /// Post-image head-context line budget for modified diff exhibits (`0` disables; defaults to [`DEFAULT_DIFF_HEAD_LINES`]).
    pub diff_head_lines: usize,
}

impl Default for VetOptions {
    fn default() -> Self {
        Self {
            model: DEFAULT_GOOGLE_DISCRIMINATOR_MODEL.to_string(),
            threshold: DEFAULT_VET_THRESHOLD,
            evidence_sufficient_threshold: DEFAULT_VET_EVIDENCE_SUFFICIENT_THRESHOLD,
            timeout: DEFAULT_GENERATION_TIMEOUT,
            max_concurrent_calls: None,
            diff_head_lines: DEFAULT_DIFF_HEAD_LINES,
        }
    }
}

/// Domain errors produced during `vet` execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VetError {
    /// Configured threshold is non-finite or outside `[0.0, 1.0]`.
    InvalidThreshold { detail: String },
    /// Configured `max_concurrent_calls` is zero (`0`).
    InvalidConcurrency { detail: String },
    /// Case-or-Controversy violation: `.intake` is missing from the incoming `Caseload`.
    MissingIntake,
    /// Prerequisite `.discovery` namespace is missing from the incoming `Caseload`.
    MissingDiscovery,
    /// Upstream `.validation` recorded one or more candidate canon lint errors.
    ValidationFailed,
    /// Direct prerequisite `.evidence` namespace is missing from the incoming `Caseload`.
    MissingEvidence,
    /// A generative model was configured on `vet` instead of a discriminative `Noul` model.
    UnsupportedGenerativeModel { specifier: String },
    /// An active canon listed in `.evidence.active_cases` is absent from the workspace snapshot.
    MissingActiveCanon { canon_ref: String },
    /// Model provider returned a transport, HTTP, block, or schema decoding error.
    Provider(ProviderError),
}

impl fmt::Display for VetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidThreshold { detail } => write!(
                f,
                "Invalid vet threshold: {detail}.\n  \
                 Hint: Pass a finite threshold in `[0.0, 1.0]` via `--vet-threshold <FLOAT>` \
                 or `{ENV_VET_THRESHOLD}` (default: `{DEFAULT_VET_THRESHOLD:.2}`)."
            ),
            Self::InvalidConcurrency { detail } => write!(
                f,
                "Invalid vet concurrency limit: {detail}.\n  \
                 Hint: Pass a positive integer (`>= 1`) via `--vet-concurrency <COUNT>` \
                 or `{ENV_VET_CONCURRENCY}` (default: `{DEFAULT_VET_MAX_CONCURRENT_CALLS}`)."
            ),
            Self::MissingIntake => write!(
                f,
                "Prima facie compliance vetting (`vet`) requires an underlying filing in `.intake` (Case-or-Controversy invariant).\n  \
                 Hint: Pipe a diff (`--diff -`), specify target paths (`src/...`, `-`, `--all-targets`), \
                 or pass `--caseload <PATH|->` with `.intake` populated."
            ),
            Self::MissingDiscovery => write!(
                f,
                "Prima facie compliance vetting (`vet`) requires a resolved `.discovery` namespace.\n  \
                 Hint: Run `canon-clerk discover` first or invoke `canon-clerk vet` with a filing source."
            ),
            Self::ValidationFailed => write!(
                f,
                "Cannot execute `vet` because one or more candidate canons failed static validation.\n  \
                 Hint: Run `canon-clerk validate` to inspect and repair malformed candidate canons."
            ),
            Self::MissingEvidence => write!(
                f,
                "Prima facie compliance vetting (`vet`) requires a resolved `.evidence` namespace from `admit`.\n  \
                 Hint: Run `canon-clerk admit` first or invoke `canon-clerk vet` directly to execute screening upstream."
            ),
            Self::UnsupportedGenerativeModel { specifier } => write!(
                f,
                "Generative model `{specifier}` cannot be used for `vet` \
                 (`vet` requires a discriminative `Noul` decision model).\n  \
                 Hint: Configure a discriminator on `--vet-model` such as `{DEFAULT_GOOGLE_DISCRIMINATOR_MODEL}` \
                 (Google Decisions), `{DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL}` (TypeSafe Jev), \
                 or `{DEFAULT_LOCAL_DISCRIMINATOR_MODEL}` (local `/v1/systemone`)."
            ),
            Self::MissingActiveCanon { canon_ref } => write!(
                f,
                "Active case canon `{canon_ref}` referenced in `.evidence.active_cases` was not found in the workspace snapshot.\n  \
                 Hint: Re-run `canon-clerk admit` or `canon-clerk vet` against the current workspace."
            ),
            Self::Provider(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for VetError {}

impl From<ProviderError> for VetError {
    fn from(err: ProviderError) -> Self {
        Self::Provider(err)
    }
}

struct PreparedVettingCase<'a> {
    canon_ref: String,
    canon: &'a Canon,
    admitted_exhibits: Vec<&'a ExhibitAssessment>,
    discriminative_plan: DiscriminativeCasePlan,
}

struct ValidatedVetThresholds {
    threshold: f64,
    evidence_sufficient_threshold: f64,
}

fn validate_vet_options(options: &VetOptions) -> Result<ValidatedVetThresholds, VetError> {
    let threshold = normalize_vetting_score(options.threshold)
        .map_err(|detail| VetError::InvalidThreshold { detail })?;
    let evidence_sufficient_threshold =
        normalize_vetting_score(options.evidence_sufficient_threshold)
            .map_err(|detail| VetError::InvalidThreshold { detail })?;
    if options.max_concurrent_calls == Some(0) {
        return Err(VetError::InvalidConcurrency {
            detail: format!(
                "max_concurrent_calls must be at least 1, got 0 (see `{ENV_VET_CONCURRENCY}`)"
            ),
        });
    }
    Ok(ValidatedVetThresholds {
        threshold,
        evidence_sufficient_threshold,
    })
}

fn attach_vet_thresholds(
    vetting: CaseloadVetting,
    thresholds: &ValidatedVetThresholds,
) -> CaseloadVetting {
    vetting
        .with_threshold(thresholds.threshold)
        .with_evidence_sufficient_threshold(thresholds.evidence_sufficient_threshold)
}

/// Executes the pure `vet` domain stage against an in-memory [`WorkspaceSnapshot`] and
/// hexagonal [`StructuredModelProvider`] (`docs/architecture/nodes/vet.md` §4).
pub fn execute_vet(
    options: &VetOptions,
    caseload: Caseload,
    workspace: &WorkspaceSnapshot,
    provider: &dyn StructuredModelProvider,
) -> Result<Caseload, VetError> {
    let thresholds = validate_vet_options(options)?;

    if caseload.vetting.is_some() {
        return Ok(caseload);
    }

    let intake = caseload.intake.as_ref().ok_or(VetError::MissingIntake)?;
    let discovery = caseload
        .discovery
        .as_ref()
        .ok_or(VetError::MissingDiscovery)?;

    if caseload
        .validation
        .as_ref()
        .is_some_and(|val| val.has_errors)
    {
        return Err(VetError::ValidationFailed);
    }

    let evidence = caseload
        .evidence
        .as_ref()
        .ok_or(VetError::MissingEvidence)?;
    if evidence.active_cases.is_empty() {
        return Ok(caseload.with_vetting(attach_vet_thresholds(
            CaseloadVetting::default(),
            &thresholds,
        )));
    }

    // When `.dismissal` is populated, vet strictly `.dismissal.retained_cases` over each case's
    // surviving retained exhibits (preserving metadata exhibits). Otherwise fall back to
    // `.evidence.active_cases` when chaining `--caseload` directly from `admit`.
    let target_case_refs: &[String] = match caseload.dismissal.as_ref() {
        Some(dismissal) => &dismissal.retained_cases,
        None => &evidence.active_cases,
    };
    if target_case_refs.is_empty() {
        return Ok(caseload.with_vetting(attach_vet_thresholds(
            CaseloadVetting::default(),
            &thresholds,
        )));
    }

    let active_entries = collect_vet_active_entries(
        target_case_refs,
        evidence,
        caseload.dismissal.as_ref(),
        workspace,
    )?;

    if active_entries.is_empty() {
        return Ok(caseload.with_vetting(attach_vet_thresholds(
            CaseloadVetting::default(),
            &thresholds,
        )));
    }

    if !is_discriminative_model(&options.model) {
        return Err(VetError::UnsupportedGenerativeModel {
            specifier: options.model.clone(),
        });
    }
    let prepared_cases = prepare_vetting_cases(
        active_entries,
        &options.model,
        intake,
        discovery,
        workspace,
        options.diff_head_lines,
    );

    let concurrency_limit = options.max_concurrent_calls.unwrap_or_else(|| {
        default_concurrency_for_model(&options.model, DEFAULT_VET_MAX_CONCURRENT_CALLS)
    });

    let cases = decision::execute_discriminative_vetting(
        &prepared_cases,
        &decision::DiscriminativeVetParams {
            vet_model: &options.model,
            threshold: thresholds.threshold,
            evidence_sufficient_threshold: thresholds.evidence_sufficient_threshold,
            concurrency_limit,
            timeout: options.timeout,
            intake,
            discovery,
            workspace,
        },
        provider,
    )?;

    Ok(caseload.with_vetting(attach_vet_thresholds(
        CaseloadVetting::from_cases(cases),
        &thresholds,
    )))
}

type ActiveVetEntry<'a> = (String, &'a Canon, Vec<&'a ExhibitAssessment>);

fn collect_vet_active_entries<'a>(
    target_case_refs: &[String],
    evidence: &'a crate::caseload::CaseloadEvidence,
    dismissal: Option<&crate::caseload::CaseloadDismissal>,
    workspace: &'a WorkspaceSnapshot,
) -> Result<Vec<ActiveVetEntry<'a>>, VetError> {
    let mut active_entries = Vec::new();
    for canon_ref in target_case_refs {
        let canon =
            workspace
                .canons
                .get(canon_ref)
                .ok_or_else(|| VetError::MissingActiveCanon {
                    canon_ref: canon_ref.clone(),
                })?;
        let mut admitted = evidence.admitted_exhibits_for(canon_ref);
        if let Some(dismissal_case) = dismissal.and_then(|d| d.cases.get(canon_ref))
            && !dismissal_case.retained_exhibits.is_empty()
        {
            let retained_set: std::collections::BTreeSet<&str> = dismissal_case
                .retained_exhibits
                .iter()
                .map(String::as_str)
                .collect();
            admitted.retain(|e| {
                crate::audit::is_metadata_plane_id(&e.file_path)
                    || retained_set.contains(e.file_path.as_str())
            });
        }
        if !admitted.is_empty() {
            active_entries.push((canon_ref.clone(), canon, admitted));
        }
    }
    Ok(active_entries)
}

fn prepare_vetting_cases<'a>(
    active_entries: Vec<(String, &'a Canon, Vec<&'a ExhibitAssessment>)>,
    vet_model: &str,
    intake: &CaseloadIntake,
    discovery: &CaseloadDiscovery,
    workspace: &WorkspaceSnapshot,
    diff_head_lines: usize,
) -> Vec<PreparedVettingCase<'a>> {
    let profile = DecisionBudgetProfile::for_model(vet_model);
    active_entries
        .into_iter()
        .map(|(canon_ref, canon, admitted)| {
            let discriminative_plan = build_discriminative_case_plan(
                &canon_ref,
                canon,
                &admitted,
                intake,
                discovery,
                workspace,
                profile,
                diff_head_lines,
            );
            PreparedVettingCase {
                canon_ref,
                canon,
                admitted_exhibits: admitted,
                discriminative_plan,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
