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

//! Case-or-Controversy guard, stage-prefixed flag scoping, and fast-forward predicates for `canon-clerk vet`.

use super::VetArgs;
use crate::caseload::{Caseload, HeuristicNode, normalize_vetting_score};
use crate::cli::CliError;
use crate::cli::admit::guards::{resolve_admit_concurrency, resolve_admit_threshold};
use crate::cli::args::CanonSelectionArgs;
use crate::cli::docket::guards::{
    has_concrete_cli_filing, resolve_docket_batch_size, resolve_docket_concurrency,
    resolve_docket_threshold,
};
use crate::cli::node_args::check_retired_tuning_env_vars;
use crate::cli::scheduler::feeders::load_optional_host_stored_config;
use crate::cli::scheduler::has_provider_overrides;
use crate::cli::telemetry::resolve_verbose_flag;
use crate::configure::StoredConfig;
use crate::intake::IntakeOptions;
use crate::vet::{
    DEFAULT_VET_MAX_CONCURRENT_CALLS, DEFAULT_VET_THRESHOLD, ENV_VET_CONCURRENCY, ENV_VET_THRESHOLD,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(super) struct VetCascadeThresholds {
    pub(super) docket_threshold: f64,
    pub(super) admit_threshold: f64,
    pub(super) vet_threshold: f64,
}

pub(super) fn resolve_and_validate_vet_cli_params(
    args: &VetArgs,
    env: &BTreeMap<String, String>,
) -> Result<(VetCascadeThresholds, Option<StoredConfig>), CliError> {
    let _ = resolve_verbose_flag(args.verbose, env)?;
    let stored = load_optional_host_stored_config(env)?;
    let stored_ref = stored.as_ref();
    let thresholds = VetCascadeThresholds {
        docket_threshold: resolve_docket_threshold(args.docket_threshold, env, stored_ref)?,
        admit_threshold: resolve_admit_threshold(args.admit_threshold, env, stored_ref)?,
        vet_threshold: resolve_vet_threshold(args.vet_threshold, env, stored_ref)?,
    };
    let _ = resolve_docket_batch_size(args.docket_batch_size, env, stored_ref)?;
    let _ = resolve_docket_concurrency(args.docket_concurrency, env, stored_ref)?;
    let _ = resolve_admit_concurrency(args.admit_concurrency, env, stored_ref)?;
    let _ = resolve_vet_concurrency(args.vet_concurrency, env, stored_ref)?;
    let _ = args.transport.resolve_retry_policy(env, stored_ref)?;
    let _ = args.transport.resolve_explicit_timeout(env, stored_ref)?;
    Ok((thresholds, stored))
}

pub(super) fn ensure_stage_prefixed_threshold_flags(args: &VetArgs) -> Result<(), CliError> {
    args.rejected_github_issue.validate_contentious("vet")?;
    args.rejected_unqualified
        .validate(&crate::cli::node_args::UnqualifiedTuningHints {
            subcommand: "vet",
            threshold_hint: "`--vet-threshold <FLOAT>`, `--admit-threshold <FLOAT>`, or `--docket-threshold <FLOAT>`",
            model_hint: "`--vet-model <PROVIDER:MODEL>`, `--admit-model <PROVIDER:MODEL>`, or `--docket-model <PROVIDER:MODEL>`",
            batch_hint: Some("`--docket-batch-size <COUNT>`"),
            concurrency_hint: "`--vet-concurrency <COUNT>`, `--admit-concurrency <COUNT>`, or `--docket-concurrency <COUNT>`",
        })?;
    let _ = args.models.resolve_node_models()?;
    if args.rejected_audit_threshold.is_some() {
        return Err(CliError::usage(
            "Out-of-closure flag `--audit-threshold` is not valid for `canon-clerk vet` (`audit` is pruned from the vet closure).\n  \
             Hint: Pass `--vet-threshold <FLOAT>` on `canon-clerk vet`, or invoke `canon-clerk audit`.",
        ));
    }
    if args.rejected_audit_concurrency.is_some() {
        return Err(CliError::usage(
            "Out-of-closure flag `--audit-concurrency` is not valid for `canon-clerk vet` (`audit` is pruned from the vet closure).\n  \
             Hint: Pass `--vet-concurrency <COUNT>` on `canon-clerk vet`, or invoke `canon-clerk audit`.",
        ));
    }
    if args.rejected_apprise_threshold.is_some() {
        return Err(CliError::usage(
            "Out-of-closure flag `--apprise-threshold` is not valid for `canon-clerk vet` (`apprise` is pruned from the vet closure).\n  \
             Hint: Pass `--vet-threshold <FLOAT>`, `--admit-threshold <FLOAT>`, or `--docket-threshold <FLOAT>` on `canon-clerk vet`.",
        ));
    }
    if args.rejected_apprise_batch_size.is_some() {
        return Err(CliError::usage(
            "Out-of-closure flag `--apprise-batch-size` is not valid for `canon-clerk vet` (`apprise` is pruned from the vet closure).\n  \
             Hint: Pass `--docket-batch-size <COUNT>` for upstream macro triage batching.",
        ));
    }
    if args.rejected_apprise_concurrency.is_some() {
        return Err(CliError::usage(
            "Out-of-closure flag `--apprise-concurrency` is not valid for `canon-clerk vet` (`apprise` is pruned from the vet closure).\n  \
             Hint: Pass `--vet-concurrency <COUNT>`, `--admit-concurrency <COUNT>`, or `--docket-concurrency <COUNT>` on `canon-clerk vet`.",
        ));
    }
    Ok(())
}

pub(crate) fn resolve_vet_threshold(
    flag_threshold: Option<f64>,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
) -> Result<f64, CliError> {
    if let Some(val) = flag_threshold {
        return normalize_vetting_score(val).map_err(|detail| {
            CliError::usage(format!(
                "Invalid `--vet-threshold` value `{val}`: {detail}.\n  \
                 Hint: Pass a finite float in `[0.0, 1.0]` via `--vet-threshold <FLOAT>` (default: `{DEFAULT_VET_THRESHOLD:.2}`)."
            ))
        });
    }

    if let Some(raw_env) = env
        .get(ENV_VET_THRESHOLD)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        let parsed = raw_env.parse::<f64>().map_err(|_| {
            CliError::usage(format!(
                "Invalid threshold `{raw_env}` in `{ENV_VET_THRESHOLD}`: expected a float in `[0.0, 1.0]`.\n  \
                 Hint: Pass `--vet-threshold <FLOAT>` or set `{ENV_VET_THRESHOLD}={DEFAULT_VET_THRESHOLD:.2}`."
            ))
        })?;
        return normalize_vetting_score(parsed).map_err(|detail| {
            CliError::usage(format!(
                "Invalid threshold `{raw_env}` in `{ENV_VET_THRESHOLD}`: {detail}.\n  \
                 Hint: Set `{ENV_VET_THRESHOLD}` to a finite value in `[0.0, 1.0]` (default: `{DEFAULT_VET_THRESHOLD:.2}`)."
            ))
        });
    }

    if let Some(stored_val) = stored.and_then(|s| s.node_threshold(HeuristicNode::Vet)) {
        return normalize_vetting_score(stored_val).map_err(|detail| {
            CliError::usage(format!(
                "Invalid `nodes.vet.threshold` value `{stored_val}` in user configuration: {detail}.\n  \
                 Hint: Configure a finite float in `[0.0, 1.0]` for `nodes.vet.threshold` or override with `--vet-threshold <FLOAT>`."
            ))
        });
    }

    Ok(DEFAULT_VET_THRESHOLD)
}

pub(crate) fn resolve_vet_concurrency(
    flag_concurrency: Option<usize>,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
) -> Result<Option<usize>, CliError> {
    check_retired_tuning_env_vars(env)?;
    if let Some(val) = flag_concurrency {
        if val == 0 {
            return Err(CliError::usage(format!(
                "Invalid `--vet-concurrency` value `0`: concurrency limit must be at least 1.\n  \
                 Hint: Pass a positive integer (`>= 1`) via `--vet-concurrency <COUNT>` or `{ENV_VET_CONCURRENCY}` (default: `{DEFAULT_VET_MAX_CONCURRENT_CALLS}`)."
            )));
        }
        return Ok(Some(val));
    }

    if let Some(raw_env) = env
        .get(ENV_VET_CONCURRENCY)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        let parsed = raw_env.parse::<usize>().ok().filter(|v| *v >= 1).ok_or_else(|| {
            CliError::usage(format!(
                "Invalid concurrency limit `{raw_env}` in `{ENV_VET_CONCURRENCY}`: expected a positive integer (`>= 1`).\n  \
                 Hint: Pass `--vet-concurrency <COUNT>` or set `{ENV_VET_CONCURRENCY}={DEFAULT_VET_MAX_CONCURRENT_CALLS}`."
            ))
        })?;
        return Ok(Some(parsed));
    }

    if let Some(stored_val) = stored.and_then(|s| s.node_concurrency(HeuristicNode::Vet)) {
        if stored_val == 0 {
            return Err(CliError::usage(format!(
                "Invalid `nodes.vet.concurrency` value `0` in user configuration: concurrency limit must be at least 1.\n  \
                 Hint: Configure a positive integer (`>= 1`) for `nodes.vet.concurrency` or override with `--vet-concurrency <COUNT>` / `{ENV_VET_CONCURRENCY}`."
            )));
        }
        return Ok(Some(stored_val));
    }

    Ok(None)
}

pub(super) fn has_docket_cli_overrides(args: &VetArgs) -> bool {
    args.docket_threshold.is_some()
        || args.docket_batch_size.is_some()
        || args.docket_concurrency.is_some()
        || args.models.docket_model.is_some()
}

pub(super) fn has_admit_cli_overrides(args: &VetArgs) -> bool {
    args.admit_threshold.is_some()
        || args.admit_concurrency.is_some()
        || args.models.admit_model.is_some()
}

pub(super) fn can_fast_forward_completed_vet(
    args: &VetArgs,
    intake_opts: &IntakeOptions,
    incoming: Option<&Caseload>,
) -> bool {
    incoming.is_some_and(|c| c.intake.is_some() && c.vetting.is_some())
        && !intake_opts.has_designated_source()
        && args.canons.is_empty()
        && args.vet_threshold.is_none()
        && args.vet_concurrency.is_none()
        && !args.models.has_overrides()
        && !has_admit_cli_overrides(args)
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
            "Case-or-Controversy violation: `canon-clerk vet` cannot vet cases without an underlying filing in `.intake`.\n  \
             Hint: Provide target paths (`src/...`, `-`, `--all-targets`), pipe a diff (`--diff -`), \
             or pass `--caseload <PATH|->` produced from an upstream filing.",
        ));
    }

    Err(CliError::usage(
        "No filing source provided for `vet`.\n  \
         Hint: Pipe a diff via standard input (`--diff -`), specify target paths (`src/...`, `-`, `--all-targets`), \
         or pass an upstream caseload (`--caseload <PATH|->`) with `.intake` populated.",
    ))
}
