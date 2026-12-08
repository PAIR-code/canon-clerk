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

//! Hidden Clap captures rejecting ambiguous unqualified or retired operational flags (`scheduling.md` §4).

use crate::cli::CliError;
use clap::Args;
use std::collections::BTreeMap;

/// Hidden captures rejecting ambiguous unqualified or retired operational flags (`scheduling.md` §4).
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct RejectedUnqualifiedTuningArgs {
    /// Hidden capture rejecting `--threshold` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "threshold", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_threshold: Option<String>,
    /// Hidden capture rejecting `--model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_model: Option<String>,
    /// Hidden capture rejecting `--batch-size` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "batch-size", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_batch_size: Option<String>,
    /// Hidden capture rejecting `--max-canons-per-call` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "max-canons-per-call", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_max_canons_per_call: Option<String>,
    /// Hidden capture rejecting `--concurrency` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "concurrency", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_concurrency: Option<String>,
    /// Hidden capture rejecting `--max-concurrent-calls` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "max-concurrent-calls", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_max_concurrent_calls: Option<String>,
}

/// Subcommand-specific remediation hints for rejecting unqualified or retired tuning flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnqualifiedTuningHints<'a> {
    /// Subcommand name displayed in usage diagnostics (for example, `"classify"` or `"audit"`).
    pub subcommand: &'a str,
    /// Stage-prefixed threshold flag hint inserted after `Hint: Pass stage-prefixed `.
    pub threshold_hint: &'a str,
    /// Stage-prefixed model flag hint inserted after `Hint: Pass --provider <slug> or stage-prefixed `.
    pub model_hint: &'a str,
    /// Optional batch-size flag hint; when `None`, falls back to
    /// `"per-stage `--apprise-batch-size <COUNT>` or `--docket-batch-size <COUNT>`"`.
    pub batch_hint: Option<&'a str>,
    /// Stage-prefixed concurrency flag hint inserted after `Hint: Pass stage-prefixed `.
    pub concurrency_hint: &'a str,
}

impl RejectedUnqualifiedTuningArgs {
    /// Rejects any ambiguous unqualified or retired alias CLI flag with exit code `2` and an actionable `Hint:`.
    ///
    /// When `hints.batch_hint` is `None`, the batch-size remediation hint falls back to
    /// `"per-stage `--apprise-batch-size <COUNT>` or `--docket-batch-size <COUNT>`"`.
    ///
    /// # Errors
    ///
    /// Returns a usage [`CliError`] (exit code `2`) if any unqualified or retired tuning flag
    /// (`--threshold`, `--model`, `--batch-size`, `--max-canons-per-call`, `--concurrency`, or
    /// `--max-concurrent-calls`) is supplied.
    pub fn validate(&self, hints: &UnqualifiedTuningHints<'_>) -> Result<(), CliError> {
        let subcommand = hints.subcommand;
        if self.rejected_threshold.is_some() {
            return Err(CliError::usage(format!(
                "Ambiguous unqualified flag `--threshold` is disallowed on `canon-clerk {subcommand}`.\n  \
                 Hint: Pass stage-prefixed {}.",
                hints.threshold_hint
            )));
        }
        if self.rejected_model.is_some() {
            return Err(CliError::usage(format!(
                "Ambiguous unqualified flag `--model` is disallowed on `canon-clerk {subcommand}`.\n  \
                 Hint: Pass `--provider <slug>` or stage-prefixed {}.",
                hints.model_hint
            )));
        }
        for flag in [
            ("--batch-size", &self.rejected_batch_size),
            ("--max-canons-per-call", &self.rejected_max_canons_per_call),
        ] {
            if flag.1.is_some() {
                let hint = hints.batch_hint.unwrap_or(
                    "per-stage `--apprise-batch-size <COUNT>` or `--docket-batch-size <COUNT>`",
                );
                return Err(CliError::usage(format!(
                    "Unqualified flag `{}` is disallowed on `canon-clerk {subcommand}`.\n  \
                     Hint: Pass {hint}.",
                    flag.0
                )));
            }
        }
        for flag in [
            ("--concurrency", &self.rejected_concurrency),
            (
                "--max-concurrent-calls",
                &self.rejected_max_concurrent_calls,
            ),
        ] {
            if flag.1.is_some() {
                return Err(CliError::usage(format!(
                    "Unqualified flag `{}` is disallowed on `canon-clerk {subcommand}`.\n  \
                     Hint: Pass stage-prefixed {}.",
                    flag.0, hints.concurrency_hint
                )));
            }
        }
        Ok(())
    }
}

/// Rejects retired `CANON_CLERK_MAX_CANONS_PER_CALL` and `CANON_CLERK_MAX_CONCURRENT_CALLS` env vars.
pub(crate) fn check_retired_tuning_env_vars(
    env: &BTreeMap<String, String>,
) -> Result<(), CliError> {
    if env
        .get("CANON_CLERK_MAX_CANONS_PER_CALL")
        .is_some_and(|v| !v.trim().is_empty())
    {
        return Err(CliError::usage(
            "Retired environment variable `CANON_CLERK_MAX_CANONS_PER_CALL` is no longer supported.\n  \
             Hint: Unset `CANON_CLERK_MAX_CANONS_PER_CALL` and set stage-prefixed `CANON_CLERK_APPRISE_BATCH_SIZE` or `CANON_CLERK_DOCKET_BATCH_SIZE`.",
        ));
    }
    if env
        .get("CANON_CLERK_MAX_CONCURRENT_CALLS")
        .is_some_and(|v| !v.trim().is_empty())
    {
        return Err(CliError::usage(
            "Retired environment variable `CANON_CLERK_MAX_CONCURRENT_CALLS` is no longer supported.\n  \
             Hint: Unset `CANON_CLERK_MAX_CONCURRENT_CALLS` and set stage-prefixed `CANON_CLERK_<STAGE>_CONCURRENCY`.",
        ));
    }
    Ok(())
}
