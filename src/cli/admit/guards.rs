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

//! Case-or-Controversy guard, stage-prefixed flag validation, and fast-forward predicates for `canon-clerk admit`.

use super::AdmitArgs;
use crate::admit::{
    DEFAULT_ADMIT_MAX_CONCURRENT_CALLS, DEFAULT_ADMIT_THRESHOLD, ENV_ADMIT_CONCURRENCY,
    ENV_ADMIT_THRESHOLD,
};
use crate::caseload::{Caseload, HeuristicNode, normalize_admissibility_score};
use crate::cli::CliError;
use crate::cli::args::CanonSelectionArgs;
use crate::cli::docket::guards::{
    has_concrete_cli_filing, resolve_docket_batch_size, resolve_docket_concurrency,
    resolve_docket_threshold,
};
use crate::cli::node_args::check_retired_tuning_env_vars;
use crate::cli::scheduler::adjudication::{
    AdjudicationPlan, AdjudicationTarget, AdmitStageConfig, DocketStageConfig,
};
use crate::cli::scheduler::feeders::load_optional_host_stored_config;
use crate::cli::scheduler::has_provider_overrides;
use crate::configure::StoredConfig;
use crate::intake::IntakeOptions;
use std::collections::BTreeMap;

/// Resolved threshold pair for the `admit` cascade closure (`docket` → `admit`).
#[derive(Debug, Clone, Copy)]
pub(super) struct AdmitCascadeThresholds {
    pub(super) docket_threshold: f64,
    pub(super) admit_threshold: f64,
}

pub(super) fn resolve_admit_cli_params(
    args: &AdmitArgs,
    env: &BTreeMap<String, String>,
) -> Result<(AdmitCascadeThresholds, Option<StoredConfig>), CliError> {
    let stored = load_optional_host_stored_config(env)?;
    let stored_ref = stored.as_ref();
    let thresholds = AdmitCascadeThresholds {
        docket_threshold: resolve_docket_threshold(args.docket_threshold, env, stored_ref)?,
        admit_threshold: resolve_admit_threshold(args.admit_threshold, env, stored_ref)?,
    };
    let _ = resolve_docket_batch_size(args.docket_batch_size, env, stored_ref)?;
    let _ = args.transport.resolve_retry_policy(env, stored_ref)?;
    let _ = args.transport.resolve_explicit_timeout(env, stored_ref)?;
    let _ = resolve_docket_concurrency(args.docket_concurrency, env, stored_ref)?;
    let _ = resolve_admit_concurrency(args.admit_concurrency, env, stored_ref)?;
    Ok((thresholds, stored))
}

pub(super) fn build_admit_plan(
    args: &AdmitArgs,
    thresholds: AdmitCascadeThresholds,
) -> Result<AdjudicationPlan<'_>, CliError> {
    Ok(AdjudicationPlan {
        target: AdjudicationTarget::Admit,
        provider: &args.provider,
        node_models: args.models.resolve_node_models()?,
        transport: &args.transport,
        diff_context: Some(&args.diff_context),
        classify: &args.classify,
        docket: DocketStageConfig {
            threshold: thresholds.docket_threshold,
            batch_size: args.docket_batch_size,
            concurrency: args.docket_concurrency,
            has_cli_overrides: has_docket_cli_overrides(args),
        },
        admit: Some(AdmitStageConfig {
            threshold: thresholds.admit_threshold,
            concurrency: args.admit_concurrency,
            has_cli_overrides: false,
        }),
        dismiss: None,
        vet: None,
        audit: None,
    })
}

pub(super) fn ensure_stage_prefixed_threshold_flags(args: &AdmitArgs) -> Result<(), CliError> {
    args.rejected_github_issue.validate_contentious("admit")?;
    args.rejected_unqualified
        .validate(&crate::cli::node_args::UnqualifiedTuningHints {
            subcommand: "admit",
            threshold_hint: "`--admit-threshold <FLOAT>` (or `--docket-threshold <FLOAT>` for upstream macro triage)",
            model_hint: "`--admit-model <PROVIDER:MODEL>` or `--docket-model <PROVIDER:MODEL>`",
            batch_hint: Some("`--docket-batch-size <COUNT>`"),
            concurrency_hint: "`--admit-concurrency <COUNT>` or `--docket-concurrency <COUNT>`",
        })?;
    let _ = args.models.resolve_node_models()?;
    if args.rejected_apprise_threshold.is_some() {
        return Err(CliError::usage(
            "Out-of-closure flag `--apprise-threshold` is not valid for `canon-clerk admit` (`apprise` is pruned from the admit closure).\n  \
             Hint: Pass `--admit-threshold <FLOAT>` (or `--docket-threshold <FLOAT>`) on `canon-clerk admit`.",
        ));
    }
    if args.rejected_apprise_batch_size.is_some() {
        return Err(CliError::usage(
            "Out-of-closure flag `--apprise-batch-size` is not valid for `canon-clerk admit` (`apprise` is pruned from the admit closure).\n  \
             Hint: Pass `--docket-batch-size <COUNT>` for upstream macro triage batching.",
        ));
    }
    if args.rejected_apprise_concurrency.is_some() {
        return Err(CliError::usage(
            "Out-of-closure flag `--apprise-concurrency` is not valid for `canon-clerk admit` (`apprise` is pruned from the admit closure).\n  \
             Hint: Pass `--admit-concurrency <COUNT>` (or `--docket-concurrency <COUNT>`) on `canon-clerk admit`.",
        ));
    }
    Ok(())
}

pub(crate) fn resolve_admit_threshold(
    flag_threshold: Option<f64>,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
) -> Result<f64, CliError> {
    if let Some(val) = flag_threshold {
        return normalize_admissibility_score(val).map_err(|detail| {
            CliError::usage(format!(
                "Invalid `--admit-threshold` value `{val}`: {detail}.\n  \
                 Hint: Pass a finite float in `[0.0, 1.0]` via `--admit-threshold <FLOAT>` (default: `{DEFAULT_ADMIT_THRESHOLD}`)."
            ))
        });
    }

    if let Some(raw_env) = env
        .get(ENV_ADMIT_THRESHOLD)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        let parsed = raw_env.parse::<f64>().map_err(|_| {
            CliError::usage(format!(
                "Invalid threshold `{raw_env}` in `{ENV_ADMIT_THRESHOLD}`: expected a float in `[0.0, 1.0]`.\n  \
                 Hint: Pass `--admit-threshold <FLOAT>` or set `{ENV_ADMIT_THRESHOLD}={DEFAULT_ADMIT_THRESHOLD}`."
            ))
        })?;
        return normalize_admissibility_score(parsed).map_err(|detail| {
            CliError::usage(format!(
                "Invalid threshold `{raw_env}` in `{ENV_ADMIT_THRESHOLD}`: {detail}.\n  \
                 Hint: Set `{ENV_ADMIT_THRESHOLD}` to a finite value in `[0.0, 1.0]` (default: `{DEFAULT_ADMIT_THRESHOLD}`)."
            ))
        });
    }

    if let Some(stored_val) = stored.and_then(|s| s.node_threshold(HeuristicNode::Admit)) {
        return normalize_admissibility_score(stored_val).map_err(|detail| {
            CliError::usage(format!(
                "Invalid `nodes.admit.threshold` value `{stored_val}` in user configuration: {detail}.\n  \
                 Hint: Configure a finite float in `[0.0, 1.0]` for `nodes.admit.threshold` or override with `--admit-threshold <FLOAT>`."
            ))
        });
    }

    Ok(DEFAULT_ADMIT_THRESHOLD)
}

pub(crate) fn resolve_admit_concurrency(
    flag_concurrency: Option<usize>,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
) -> Result<Option<usize>, CliError> {
    check_retired_tuning_env_vars(env)?;
    if let Some(val) = flag_concurrency {
        if val == 0 {
            return Err(CliError::usage(format!(
                "Invalid `--admit-concurrency` value `0`: concurrency limit must be at least 1.\n  \
                 Hint: Pass a positive integer (`>= 1`) via `--admit-concurrency <COUNT>` or `{ENV_ADMIT_CONCURRENCY}` (default: `{DEFAULT_ADMIT_MAX_CONCURRENT_CALLS}`)."
            )));
        }
        return Ok(Some(val));
    }

    if let Some(raw_env) = env
        .get(ENV_ADMIT_CONCURRENCY)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        let parsed = raw_env.parse::<usize>().ok().filter(|v| *v >= 1).ok_or_else(|| {
            CliError::usage(format!(
                "Invalid concurrency limit `{raw_env}` in `{ENV_ADMIT_CONCURRENCY}`: expected a positive integer (`>= 1`).\n  \
                 Hint: Pass `--admit-concurrency <COUNT>` or set `{ENV_ADMIT_CONCURRENCY}={DEFAULT_ADMIT_MAX_CONCURRENT_CALLS}`."
            ))
        })?;
        return Ok(Some(parsed));
    }

    if let Some(stored_val) = stored.and_then(|s| s.node_concurrency(HeuristicNode::Admit)) {
        if stored_val == 0 {
            return Err(CliError::usage(format!(
                "Invalid `nodes.admit.concurrency` value `0` in user configuration: concurrency limit must be at least 1.\n  \
                 Hint: Configure a positive integer (`>= 1`) for `nodes.admit.concurrency` or override with `--admit-concurrency <COUNT>` / `{ENV_ADMIT_CONCURRENCY}`."
            )));
        }
        return Ok(Some(stored_val));
    }

    Ok(None)
}

pub(super) fn has_docket_cli_overrides(args: &AdmitArgs) -> bool {
    args.docket_threshold.is_some()
        || args.docket_batch_size.is_some()
        || args.docket_concurrency.is_some()
        || args.models.docket_model.is_some()
}

pub(super) fn can_fast_forward_completed_admit(
    args: &AdmitArgs,
    intake_opts: &IntakeOptions,
    incoming: Option<&Caseload>,
) -> bool {
    incoming.is_some_and(|c| c.intake.is_some() && c.evidence.is_some())
        && !intake_opts.has_designated_source()
        && args.canons.is_empty()
        && args.admit_threshold.is_none()
        && args.admit_concurrency.is_none()
        && !args.models.has_overrides()
        && !has_docket_cli_overrides(args)
        && !has_provider_overrides(&args.provider)
}

pub(super) fn enforce_filing_and_case_guard(
    intake_opts: &IntakeOptions,
    canons: &CanonSelectionArgs,
    incoming: Option<&Caseload>,
) -> Result<(), CliError> {
    let cli_has_filing = has_concrete_cli_filing(intake_opts);
    let upstream_has_intake = incoming.is_some_and(|c| c.intake.is_some());

    if cli_has_filing || upstream_has_intake {
        return Ok(());
    }

    if !canons.is_empty() || incoming.is_some() {
        return Err(CliError::usage(
            "Case-or-Controversy violation: `canon-clerk admit` cannot screen exhibits without an underlying filing in `.intake`.\n  \
             Hint: Provide target paths (`src/...`, `-`, `--all-targets`), pipe a diff (`--diff -`), \
             or pass `--caseload <PATH|->` produced from an upstream filing.",
        ));
    }

    Err(CliError::usage(
        "No filing source provided for `admit`.\n  \
         Hint: Pipe a diff via standard input (`--diff -`), specify target paths (`src/...`, `-`, `--all-targets`), \
         or pass an upstream caseload (`--caseload <PATH|->`) with `.intake` populated.",
    ))
}
