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

//! Stage-prefixed flag validation, threshold resolution, and issue intent resolution for `canon-clerk screen`.

use super::ScreenArgs;
use crate::caseload::{
    DEFAULT_GOOGLE_DISCRIMINATOR_MODEL, HeuristicNode, ScreeningOutcome, normalize_screening_score,
};
use crate::cli::CliError;
use crate::cli::node_args::UnqualifiedTuningHints;
use crate::cli::provenance::StageDisposition;
use crate::configure::StoredConfig;
use crate::github::{GithubChecksClient, resolve_github_issue_inquiry};
use crate::screen::{DEFAULT_SCREEN_THRESHOLD, ENV_SCREEN_THRESHOLD, ScreenError};
use std::collections::BTreeMap;

/// Resolves `--screen-threshold` / `CANON_CLERK_SCREEN_THRESHOLD` / `nodes.screen.threshold` / `0.5`.
pub(crate) fn resolve_screen_threshold(
    flag_threshold: Option<f64>,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
) -> Result<f64, CliError> {
    if let Some(val) = flag_threshold {
        return normalize_screening_score(val).map_err(|detail| {
            CliError::usage(format!(
                "Invalid `--screen-threshold` value `{val}`: {detail}.\n  \
                 Hint: Pass a finite float in `[0.0, 1.0]` via `--screen-threshold <FLOAT>` (default: `{DEFAULT_SCREEN_THRESHOLD}`)."
            ))
        });
    }

    if let Some(raw_env) = env
        .get(ENV_SCREEN_THRESHOLD)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        let parsed = raw_env.parse::<f64>().map_err(|_| {
            CliError::usage(format!(
                "Invalid threshold `{raw_env}` in `{ENV_SCREEN_THRESHOLD}`: expected a float in `[0.0, 1.0]`.\n  \
                 Hint: Pass `--screen-threshold <FLOAT>` or set `{ENV_SCREEN_THRESHOLD}={DEFAULT_SCREEN_THRESHOLD}`."
            ))
        })?;
        return normalize_screening_score(parsed).map_err(|detail| {
            CliError::usage(format!(
                "Invalid threshold `{raw_env}` in `{ENV_SCREEN_THRESHOLD}`: {detail}.\n  \
                 Hint: Set `{ENV_SCREEN_THRESHOLD}` to a finite value in `[0.0, 1.0]` (default: `{DEFAULT_SCREEN_THRESHOLD}`)."
            ))
        });
    }

    if let Some(stored_val) = stored.and_then(|s| s.node_threshold(HeuristicNode::Screen)) {
        return normalize_screening_score(stored_val).map_err(|detail| {
            CliError::usage(format!(
                "Invalid `nodes.screen.threshold` value `{stored_val}` in user configuration: {detail}.\n  \
                 Hint: Configure a finite float in `[0.0, 1.0]` for `nodes.screen.threshold` or override with `--screen-threshold <FLOAT>`."
            ))
        });
    }

    Ok(DEFAULT_SCREEN_THRESHOLD)
}

/// Maps a domain [`ScreenError`] to an exit-code-2 [`CliError`] with actionable CLI remediation hints.
pub(crate) fn map_screen_error(err: ScreenError) -> CliError {
    match err {
        ScreenError::InvalidThreshold { detail } => CliError::usage(format!(
            "Invalid screen threshold: {detail}.\n  \
             Hint: Pass a finite float in `[0.0, 1.0]` via `--screen-threshold <FLOAT>` or `{ENV_SCREEN_THRESHOLD}` (default: `{DEFAULT_SCREEN_THRESHOLD}`)."
        )),
        ScreenError::MissingIntent => CliError::usage(
            "Prospective screening requires a non-empty design intent.\n  \
             Hint: Pass inquiry text (`canon-clerk screen \"...\"` or `--intent <TEXT>` on `apprise`), `--github-issue [<NUMBER>]`, or `--caseload <PATH|->` with `.intake.intent` populated.",
        ),
        ScreenError::MissingSurvey => CliError::usage(
            "Missing upstream `.survey` namespace required by `screen`.\n  \
             Hint: Run `canon-clerk survey` first or let `screen`/`apprise` execute the `[intake, survey, configure, screen]` closure without a partial `--caseload`.",
        ),
        ScreenError::MissingConfig => CliError::usage(
            "Missing upstream `.config.nodes.screen` binding required by `screen`.\n  \
             Hint: Run `canon-clerk configure` or pass `--provider <slug>` / `--screen-model <PROVIDER:MODEL>`.",
        ),
        ScreenError::UnsupportedGenerativeModel { specifier } => CliError::usage(format!(
            "Model `{specifier}` is a generative model, but `screen` requires a discriminative `Noul` model.\n  \
             Hint: Configure a discriminative model via `--screen-model <PROVIDER:MODEL>` or `CANON_CLERK_SCREEN_MODEL` (for example, `{DEFAULT_GOOGLE_DISCRIMINATOR_MODEL}`)."
        )),
        ScreenError::Provider(provider_err) => CliError::usage(format!(
            "Screen provider error: {provider_err}.\n  \
             Hint: Verify your provider credentials/endpoint (`canon-clerk probe`) or adjust `--timeout` / `--max-retries` / `--screen-model`."
        )),
    }
}

/// Maps a [`ScreeningOutcome`] to its Pipeline Funnel Provenance [`StageDisposition`].
pub(crate) fn screen_disposition_for_outcome(outcome: ScreeningOutcome) -> StageDisposition {
    match outcome {
        ScreeningOutcome::Eligible => StageDisposition::Executed,
        ScreeningOutcome::OutOfScope | ScreeningOutcome::NonActionable => {
            StageDisposition::ScreenNonEligible
        }
        ScreeningOutcome::Adversarial => StageDisposition::ScreenAdversarial,
    }
}

pub(super) fn validate_screen_flags(args: &ScreenArgs) -> Result<(), CliError> {
    args.rejected_unqualified
        .validate(&UnqualifiedTuningHints {
            subcommand: "screen",
            threshold_hint: "`--screen-threshold <FLOAT>` (or set `CANON_CLERK_SCREEN_THRESHOLD`)",
            model_hint: "`--screen-model <PROVIDER:MODEL>`",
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
                "Out-of-closure flag `{flag}` is not valid for `canon-clerk screen`.\n  \
                 Hint: Pass `--screen-threshold <FLOAT>` for prospective inquiry screening."
            )));
        }
    }
    Ok(())
}

pub(super) fn resolve_screen_intent(
    args: &ScreenArgs,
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
