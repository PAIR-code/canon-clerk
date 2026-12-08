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

//! Stage-prefixed flag validation, threshold resolution, and issue intent resolution for `canon-clerk classify`.

use super::ClassifyArgs;
use crate::caseload::{ClassificationOutcome, HeuristicNode, normalize_classification_score};
use crate::classify::{DEFAULT_CLASSIFY_THRESHOLD, ENV_CLASSIFY_THRESHOLD};
use crate::cli::CliError;
use crate::cli::node_args::UnqualifiedTuningHints;
use crate::cli::provenance::StageDisposition;
use crate::configure::StoredConfig;
use crate::github::{GithubChecksClient, resolve_github_issue_inquiry};
use std::collections::BTreeMap;

/// Resolves `--classify-threshold` / `CANON_CLERK_CLASSIFY_THRESHOLD` / `nodes.classify.threshold` / `0.5`.
pub(crate) fn resolve_classify_threshold(
    flag_threshold: Option<f64>,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
) -> Result<f64, CliError> {
    if let Some(val) = flag_threshold {
        return normalize_classification_score(val).map_err(|detail| {
            CliError::usage(format!(
                "Invalid `--classify-threshold` value `{val}`: {detail}.\n  \
                 Hint: Pass a finite float in `[0.0, 1.0]` via `--classify-threshold <FLOAT>` (default: `{DEFAULT_CLASSIFY_THRESHOLD}`)."
            ))
        });
    }

    if let Some(raw_env) = env
        .get(ENV_CLASSIFY_THRESHOLD)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        let parsed = raw_env.parse::<f64>().map_err(|_| {
            CliError::usage(format!(
                "Invalid threshold `{raw_env}` in `{ENV_CLASSIFY_THRESHOLD}`: expected a float in `[0.0, 1.0]`.\n  \
                 Hint: Pass `--classify-threshold <FLOAT>` or set `{ENV_CLASSIFY_THRESHOLD}={DEFAULT_CLASSIFY_THRESHOLD}`."
            ))
        })?;
        return normalize_classification_score(parsed).map_err(|detail| {
            CliError::usage(format!(
                "Invalid threshold `{raw_env}` in `{ENV_CLASSIFY_THRESHOLD}`: {detail}.\n  \
                 Hint: Set `{ENV_CLASSIFY_THRESHOLD}` to a finite value in `[0.0, 1.0]` (default: `{DEFAULT_CLASSIFY_THRESHOLD}`)."
            ))
        });
    }

    if let Some(stored_val) = stored.and_then(|s| s.node_threshold(HeuristicNode::Classify)) {
        return normalize_classification_score(stored_val).map_err(|detail| {
            CliError::usage(format!(
                "Invalid `nodes.classify.threshold` value `{stored_val}` in user configuration: {detail}.\n  \
                 Hint: Configure a finite float in `[0.0, 1.0]` for `nodes.classify.threshold` or override with `--classify-threshold <FLOAT>`."
            ))
        });
    }

    Ok(DEFAULT_CLASSIFY_THRESHOLD)
}

/// Maps a [`ClassificationOutcome`] to its Pipeline Funnel Provenance [`StageDisposition`].
pub(crate) fn classify_disposition_for_outcome(outcome: ClassificationOutcome) -> StageDisposition {
    match outcome {
        ClassificationOutcome::Eligible => StageDisposition::Executed,
        ClassificationOutcome::OutOfScope | ClassificationOutcome::NonActionable => {
            StageDisposition::ClassifyNonEligible
        }
        ClassificationOutcome::Adversarial => StageDisposition::ClassifyAdversarial,
    }
}

pub(super) fn validate_classify_flags(args: &ClassifyArgs) -> Result<(), CliError> {
    args.rejected_unqualified
        .validate(&UnqualifiedTuningHints {
            subcommand: "classify",
            threshold_hint: "`--classify-threshold <FLOAT>` (or set `CANON_CLERK_CLASSIFY_THRESHOLD`)",
            model_hint: "`--classify-model <PROVIDER:MODEL>`",
            batch_hint: None,
            concurrency_hint: "a stage-prefixed `--<stage>-concurrency <COUNT>` on multi-batch stages",
        })?;
    let _ = args.models.resolve_node_models()?;
    for (flag, val) in [
        ("--apprise-threshold", &args.rejected_apprise_threshold),
        ("--docket-threshold", &args.rejected_docket_threshold),
        ("--admit-threshold", &args.rejected_admit_threshold),
        ("--vet-threshold", &args.rejected_vet_threshold),
        ("--audit-threshold", &args.rejected_audit_threshold),
    ] {
        if val.is_some() {
            return Err(CliError::usage(format!(
                "Out-of-closure flag `{flag}` is not valid for `canon-clerk classify`.\n  \
                 Hint: Pass `--classify-threshold <FLOAT>` for prospective inquiry classification."
            )));
        }
    }
    Ok(())
}

pub(super) fn resolve_classify_intent(
    args: &ClassifyArgs,
    env: &BTreeMap<String, String>,
) -> Result<Option<String>, CliError> {
    let issue_intent = if let Some(issue_arg) = args.github_issue {
        let client = GithubChecksClient::new();
        let resolved =
            resolve_github_issue_inquiry(issue_arg, args.github_repo.as_deref(), env, &client)
                .map_err(|err| CliError::usage(err.to_string()))?;
        Some(resolved.format_as_intent())
    } else {
        None
    };

    if let Some(explicit) = &args.intent {
        return Ok(Some(explicit.clone()));
    }
    Ok(issue_intent)
}
