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

//! CLI driving adapter for the `canon-clerk dismiss` subcommand (`docs/architecture/nodes/dismiss.md` §5).

mod render;
mod stages;

use crate::caseload::{Caseload, HeuristicNode};
use crate::cli::CliError;
use crate::cli::args::{
    CanonSelectionArgs, CaseloadIoArgs, DiffContextArgs, FilingSourceArgs, ProviderConfigArgs,
    ProviderTransportArgs, RejectedGithubIssueArgs, SortOrder,
};
use crate::cli::node_args::{DismissNodeModelArgs, RejectedUnqualifiedTuningArgs};
use crate::cli::scheduler::ClosureBackend;
use crate::cli::scheduler::feeders::load_optional_host_stored_config;
use crate::configure::StoredConfig;
use crate::discover::WorkspaceSnapshot;
use crate::dismiss::{DEFAULT_DISMISS_MAX_CONCURRENT_CALLS, ENV_DISMISS_CONCURRENCY};
use crate::provider::StructuredModelProvider;
use crate::telemetry::TelemetrySession;
use clap::{Args, ValueEnum};
use stages::run_dismiss_inner;
use std::collections::BTreeMap;
use std::env;
use std::io::{Read, Write};
use std::num::NonZeroUsize;

/// Output presentation format for `canon-clerk dismiss`.
#[derive(ValueEnum, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DismissFormat {
    /// Human-readable Pipeline Funnel Provenance receipt and Dismissal Manifest.
    #[default]
    Stylish,
    /// Full cumulative `Caseload` JSON envelope.
    Json,
    /// Tab-separated (`<canon>\t<disposition>\t<reason>\t<summary>`) lines.
    Compact,
}

/// Command-line arguments for `canon-clerk dismiss`.
#[derive(Args, Debug, Clone, Default, PartialEq)]
#[command(
    about = "Pre-trial procedural dismissal and exemption screening prior to compliance vetting",
    long_about = "Pre-Trial Procedural Dismissal & Exemption Screening stage of the Caseload DAG (Adjudication Track). Executes the guarded [intake, discover, validate, configure, docket, admit, dismiss] closure to drop non-applicable, diff-unaffected, or sanctioned-exception exhibits, escalate unsanctioned exception claims directly to `audit`, and retain remaining exhibits for `vet`.",
    after_long_help = "Examples:\n  git diff origin/main | canon-clerk dismiss --diff -\n  canon-clerk dismiss src/cli src/vet\n  canon-clerk dismiss --caseload caseload-admit.json --json"
)]
pub struct DismissArgs {
    #[command(flatten)]
    pub filing: FilingSourceArgs,

    #[command(flatten)]
    pub rejected_github_issue: RejectedGithubIssueArgs,

    #[command(flatten)]
    pub canons: CanonSelectionArgs,

    /// Maximum concurrent in-flight per-case dismissal calls (when omitted, falls back to `CANON_CLERK_DISMISS_CONCURRENCY`, `nodes.dismiss.concurrency`, then `4`).
    #[arg(
        long = "dismiss-concurrency",
        value_name = "COUNT",
        help_heading = "Dismiss Options",
        help = "Maximum concurrent in-flight per-case dismissal calls (default: 4; fallback env: CANON_CLERK_DISMISS_CONCURRENCY)"
    )]
    pub dismiss_concurrency: Option<usize>,

    /// Upstream evidentiary admissibility score threshold in `[0.0, 1.0]` (when omitted, falls back to `CANON_CLERK_ADMIT_THRESHOLD`, `nodes.admit.threshold`, then `0.50`).
    #[arg(
        long = "admit-threshold",
        value_name = "FLOAT",
        allow_hyphen_values = true,
        help_heading = "Admit Options"
    )]
    pub admit_threshold: Option<f64>,

    /// Upstream maximum concurrent in-flight per-case `admit` calls (when omitted, falls back to `CANON_CLERK_ADMIT_CONCURRENCY`, `nodes.admit.concurrency`, then the active model's default concurrency cap).
    #[arg(
        long = "admit-concurrency",
        value_name = "COUNT",
        help_heading = "Admit Options"
    )]
    pub admit_concurrency: Option<usize>,

    /// Upstream subject-matter jurisdiction threshold in `[0.0, 1.0]` (when omitted, falls back to `CANON_CLERK_DOCKET_THRESHOLD`, `nodes.docket.threshold`, then `0.50`).
    #[arg(
        long = "docket-threshold",
        value_name = "FLOAT",
        allow_hyphen_values = true,
        help_heading = "Docket Options"
    )]
    pub docket_threshold: Option<f64>,

    /// Upstream maximum candidate canons per `docket` call (when omitted, falls back to `CANON_CLERK_DOCKET_BATCH_SIZE`, `nodes.docket.batchSize`, then the active model's default batch budget).
    #[arg(
        long = "docket-batch-size",
        value_name = "COUNT",
        help_heading = "Docket Options"
    )]
    pub docket_batch_size: Option<usize>,

    /// Upstream maximum concurrent in-flight `docket` calls when batched (when omitted, falls back to `CANON_CLERK_DOCKET_CONCURRENCY`, `nodes.docket.concurrency`, then the active model's default concurrency cap).
    #[arg(
        long = "docket-concurrency",
        value_name = "COUNT",
        help_heading = "Docket Options"
    )]
    pub docket_concurrency: Option<usize>,

    #[command(flatten)]
    pub classify: crate::cli::ClassifyStageArgs,

    #[command(flatten)]
    pub rejected_unqualified: RejectedUnqualifiedTuningArgs,

    #[command(flatten)]
    pub models: DismissNodeModelArgs,

    #[command(flatten)]
    pub provider: ProviderConfigArgs,

    #[command(flatten)]
    pub transport: ProviderTransportArgs,

    #[command(flatten)]
    pub diff_context: DiffContextArgs,

    /// Output format (`stylish`, `json`, or `compact`).
    #[arg(long = "format", value_enum, default_value_t = DismissFormat::Stylish, help_heading = "Output Options")]
    pub format: DismissFormat,

    /// Terminal presentation ordering (`canon`, `score-asc`, or `score-desc`).
    #[arg(long = "sort", value_enum, default_value_t = SortOrder::Canon, help_heading = "Output Options")]
    pub sort: SortOrder,

    #[command(flatten)]
    pub caseload: CaseloadIoArgs,
}

impl Eq for DismissArgs {}

impl DismissArgs {
    /// Returns effective output format (`--json` alias takes precedence over `--format`).
    pub fn effective_format(&self) -> DismissFormat {
        if self.caseload.json {
            DismissFormat::Json
        } else {
            self.format
        }
    }
}

/// Resolves `--dismiss-concurrency` -> `CANON_CLERK_DISMISS_CONCURRENCY` -> `nodes.dismiss.concurrency`.
pub(crate) fn resolve_dismiss_concurrency(
    cli_val: Option<usize>,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
) -> Result<Option<NonZeroUsize>, CliError> {
    if let Some(v) = cli_val {
        let nz = NonZeroUsize::new(v).ok_or_else(|| {
            CliError::usage(format!(
                "Invalid `--dismiss-concurrency` value `0`: must be at least 1 (default: {DEFAULT_DISMISS_MAX_CONCURRENT_CALLS})."
            ))
        })?;
        return Ok(Some(nz));
    }
    if let Some(raw) = env.get(ENV_DISMISS_CONCURRENCY).map(|s| s.trim())
        && !raw.is_empty()
    {
        let parsed: usize = raw.parse().map_err(|_| {
            CliError::usage(format!(
                "Invalid `{ENV_DISMISS_CONCURRENCY}` value `{raw}`: expected a positive integer (`>= 1`)."
            ))
        })?;
        let nz = NonZeroUsize::new(parsed).ok_or_else(|| {
            CliError::usage(format!(
                "Invalid `{ENV_DISMISS_CONCURRENCY}` value `0`: must be at least 1."
            ))
        })?;
        return Ok(Some(nz));
    }
    Ok(stored
        .and_then(|s| s.node_concurrency(HeuristicNode::Dismiss))
        .and_then(NonZeroUsize::new))
}

fn run_dismiss_with_host_config_and_backend(
    args: &DismissArgs,
    env: &BTreeMap<String, String>,
    backend: &ClosureBackend<'_>,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    let stored_config = load_optional_host_stored_config(env)?;
    run_dismiss_inner(args, env, stored_config, backend, stdin, stdout, telemetry)
}

/// Executes `canon-clerk dismiss` against the current workspace on disk with live providers.
///
/// # Errors
///
/// Returns a [`CliError`] with exit code `2` on invalid flags, missing filing input, missing
/// provider credentials, or model provider errors, and exit code `1` on canon validation failure
/// or workspace I/O errors.
pub fn run_dismiss_live_with_telemetry(
    args: &DismissArgs,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    let cwd = env::current_dir()
        .map_err(|e| CliError::runtime(format!("Failed to determine working directory: {e}")))?;
    let env_map: BTreeMap<String, String> = env::vars().collect();
    run_dismiss_with_host_config_and_backend(
        args,
        &env_map,
        &ClosureBackend::LiveDisk {
            workspace_root: &cwd,
        },
        stdin,
        stdout,
        telemetry,
    )
}

/// Executes `canon-clerk dismiss` hermetically against an in-memory snapshot and provider.
///
/// When `stored_config` is `None`, persisted configuration overrides are omitted and settings
/// resolve strictly from CLI flags in `args`, `env`, and built-in stage defaults.
///
/// # Errors
///
/// Returns a [`CliError`] with exit code `2` on invalid flags, missing filing input, missing
/// provider credentials, or model provider errors, and exit code `1` on canon validation failure
/// or output serialization errors.
pub fn run_dismiss_with_snapshot_and_provider(
    args: &DismissArgs,
    env: &BTreeMap<String, String>,
    stored_config: Option<StoredConfig>,
    workspace: &WorkspaceSnapshot,
    provider: &dyn StructuredModelProvider,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
) -> Result<Caseload, CliError> {
    run_dismiss_inner(
        args,
        env,
        stored_config,
        &ClosureBackend::Hermetic {
            workspace,
            provider,
        },
        stdin,
        stdout,
        &TelemetrySession::noop(),
    )
}

#[cfg(test)]
mod tests;
