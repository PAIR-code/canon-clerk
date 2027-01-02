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

//! Input resolution, specificity cascades, and validation guards for `canon-clerk trial`.

use crate::caseload::{
    Caseload, DEFAULT_TRIAL_CLEAR_THRESHOLD, DEFAULT_TRIAL_FAIL_THRESHOLD, HeuristicNode,
    TrialThresholdBand, normalize_trial_score,
};
use crate::cli::CliError;
use crate::configure::StoredConfig;
use crate::trial::{ENV_TRIAL_CLEAR_THRESHOLD, ENV_TRIAL_CONCURRENCY, ENV_TRIAL_FAIL_THRESHOLD};
use std::collections::BTreeMap;
use std::num::NonZeroUsize;

/// Resolves `--trial-clear-threshold` following CLI > `CANON_CLERK_TRIAL_CLEAR_THRESHOLD` > `nodes.trial.clearThreshold` > [`DEFAULT_TRIAL_CLEAR_THRESHOLD`].
///
/// When `cli_val` is `None`, resolution falls back to `CANON_CLERK_TRIAL_CLEAR_THRESHOLD`, then
/// `stored` (`nodes.trial.clearThreshold`, skipped when `stored` is `None`), and finally
/// [`DEFAULT_TRIAL_CLEAR_THRESHOLD`] (`0.80`).
///
/// # Errors
///
/// Returns a usage [`CliError`] (exit code `2`) if the resolved value is non-numeric, non-finite, or outside `[0.0, 1.0]`.
pub fn resolve_trial_clear_threshold(
    cli_val: Option<f64>,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
) -> Result<f64, CliError> {
    let raw = if let Some(val) = cli_val {
        val
    } else if let Some(env_raw) = env
        .get(ENV_TRIAL_CLEAR_THRESHOLD)
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        env_raw.parse::<f64>().map_err(|_| {
            CliError::usage(format!(
                "Invalid `{ENV_TRIAL_CLEAR_THRESHOLD}` value `{env_raw}`: expected a number in [0.0, 1.0].\n  \
                 Hint: Set `{ENV_TRIAL_CLEAR_THRESHOLD}` to a finite number between 0.0 and 1.0 (e.g., {DEFAULT_TRIAL_CLEAR_THRESHOLD:.2})."
            ))
        })?
    } else if let Some(stored_val) =
        stored.and_then(|s| s.node_clear_threshold(HeuristicNode::Trial))
    {
        stored_val
    } else {
        DEFAULT_TRIAL_CLEAR_THRESHOLD
    };

    normalize_trial_score(raw).map_err(|detail| {
        CliError::usage(format!(
            "Invalid `--trial-clear-threshold`: {detail}.\n  \
             Hint: Pass a finite number in [0.0, 1.0] (default: {DEFAULT_TRIAL_CLEAR_THRESHOLD:.2})."
        ))
    })
}

/// Resolves `--trial-fail-threshold` following CLI > `CANON_CLERK_TRIAL_FAIL_THRESHOLD` > `nodes.trial.failThreshold` > [`DEFAULT_TRIAL_FAIL_THRESHOLD`].
///
/// When `cli_val` is `None`, resolution falls back to `CANON_CLERK_TRIAL_FAIL_THRESHOLD`, then
/// `stored` (`nodes.trial.failThreshold`, skipped when `stored` is `None`), and finally
/// [`DEFAULT_TRIAL_FAIL_THRESHOLD`] (`0.80`).
///
/// # Errors
///
/// Returns a usage [`CliError`] (exit code `2`) if the resolved value is non-numeric, non-finite, or outside `[0.0, 1.0]`.
pub fn resolve_trial_fail_threshold(
    cli_val: Option<f64>,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
) -> Result<f64, CliError> {
    let raw = if let Some(val) = cli_val {
        val
    } else if let Some(env_raw) = env
        .get(ENV_TRIAL_FAIL_THRESHOLD)
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        env_raw.parse::<f64>().map_err(|_| {
            CliError::usage(format!(
                "Invalid `{ENV_TRIAL_FAIL_THRESHOLD}` value `{env_raw}`: expected a number in [0.0, 1.0].\n  \
                 Hint: Set `{ENV_TRIAL_FAIL_THRESHOLD}` to a finite number between 0.0 and 1.0 (e.g., {DEFAULT_TRIAL_FAIL_THRESHOLD:.2})."
            ))
        })?
    } else if let Some(stored_val) =
        stored.and_then(|s| s.node_fail_threshold(HeuristicNode::Trial))
    {
        stored_val
    } else {
        DEFAULT_TRIAL_FAIL_THRESHOLD
    };

    normalize_trial_score(raw).map_err(|detail| {
        CliError::usage(format!(
            "Invalid `--trial-fail-threshold`: {detail}.\n  \
             Hint: Pass a finite number in [0.0, 1.0] (default: {DEFAULT_TRIAL_FAIL_THRESHOLD:.2})."
        ))
    })
}

/// Optional CLI threshold overrides passed into [`resolve_trial_threshold_band`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TrialThresholdOverrides {
    /// Optional CLI `--trial-clear-threshold` value; when `None`, falls back to env, stored config, then `0.80`.
    pub clear: Option<f64>,
    /// Optional CLI `--trial-fail-threshold` value; when `None`, falls back to env, stored config, then `0.80`.
    pub fail: Option<f64>,
}

/// Resolves the paired [`TrialThresholdBand`] for `trial`.
///
/// When `cli.clear` or `cli.fail` is `None`, resolution falls back through the corresponding
/// `CANON_CLERK_TRIAL_*` environment variable, `stored` (`nodes.trial.clearThreshold` /
/// `nodes.trial.failThreshold`, skipped when `stored` is `None`), and the built-in `0.80 / 0.80` default.
///
/// # Errors
///
/// Returns a usage [`CliError`] (exit code `2`) if either threshold is invalid.
pub fn resolve_trial_threshold_band(
    cli: TrialThresholdOverrides,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
) -> Result<TrialThresholdBand, CliError> {
    Ok(TrialThresholdBand {
        clear_threshold: resolve_trial_clear_threshold(cli.clear, env, stored)?,
        fail_threshold: resolve_trial_fail_threshold(cli.fail, env, stored)?,
    })
}

/// Resolves optional `--trial-concurrency` following CLI > `CANON_CLERK_TRIAL_CONCURRENCY` > `nodes.trial.concurrency`.
///
/// When `cli_val` is `None`, falls back to `CANON_CLERK_TRIAL_CONCURRENCY` and then `stored`
/// (`nodes.trial.concurrency`, skipped when `stored` is `None`). Returns `Ok(None)` when no
/// concurrency cap is configured across any tier, leaving concurrency at the stage's model-class default.
///
/// # Errors
///
/// Returns a usage [`CliError`] (exit code `2`) if a supplied concurrency value is `0` or non-integer.
pub fn resolve_trial_concurrency(
    cli_val: Option<usize>,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
) -> Result<Option<NonZeroUsize>, CliError> {
    let raw = if let Some(val) = cli_val {
        Some(val)
    } else if let Some(env_raw) = env
        .get(ENV_TRIAL_CONCURRENCY)
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let parsed = env_raw.parse::<usize>().map_err(|_| {
            CliError::usage(format!(
                "Invalid `{ENV_TRIAL_CONCURRENCY}` value `{env_raw}`: expected a positive integer (>= 1).\n  \
                 Hint: Set `{ENV_TRIAL_CONCURRENCY}=4`, unset `{ENV_TRIAL_CONCURRENCY}`, or pass `--trial-concurrency 4`."
            ))
        })?;
        Some(parsed)
    } else {
        stored.and_then(|s| s.node_concurrency(HeuristicNode::Trial))
    };

    match raw {
        None => Ok(None),
        Some(0) => Err(CliError::usage(format!(
            "Invalid `--trial-concurrency`: must be a positive integer (>= 1), got 0.\n  \
             Hint: Pass `--trial-concurrency 4` or set `{ENV_TRIAL_CONCURRENCY}=4`."
        ))),
        Some(n) => Ok(NonZeroUsize::new(n)),
    }
}

/// Returns `true` when `caseload.trial` is already populated and no CLI overrides force recomputation.
pub(super) fn can_fast_forward_completed_trial(caseload: &Caseload, has_overrides: bool) -> bool {
    caseload.trial.is_some() && !has_overrides
}
