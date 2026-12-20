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

//! CLI argument definitions and flag resolution cascades for `canon-clerk classify`.

use crate::caseload::{HeuristicNode, normalize_classification_score};
use crate::classify::{
    DEFAULT_CLASSIFY_MAX_CONCURRENT_CALLS, DEFAULT_CLASSIFY_THRESHOLD, ENV_CLASSIFY_CONCURRENCY,
    ENV_CLASSIFY_THRESHOLD,
};
use crate::cli::CliError;
use crate::cli::args::{
    CaseloadIoArgs, FilingSourceArgs, ProviderConfigArgs, ProviderTransportArgs,
    RejectedGithubIssueArgs,
};
use crate::cli::node_args::{
    RejectedUnqualifiedTuningArgs, insert_opt, reject_out_of_closure_model_flag,
};
use crate::configure::StoredConfig;
use crate::provider::default_concurrency_for_model;
use clap::{Args, ValueEnum};
use std::collections::BTreeMap;
use std::num::NonZeroUsize;

const CLASSIFY_EXAMPLES: &str = "\
Examples:
  # Classify target files across the full built-in semantic-class vocabulary:
  canon-clerk classify README.md AGENTS.md docs/architecture/overview.md

  # Narrow standalone classification to specific semantic classes:
  canon-clerk classify docs/ --classify-semantic-class diataxis:tutorial --classify-semantic-class audience:ai

  # Resolve deferred semantic-class triggers on an upstream Caseload:
  canon-clerk classify --caseload caseload-3.json --json

  # Emit tab-separated compact score rows:
  canon-clerk classify docs/guide.md --format compact";

/// Output presentation format for `canon-clerk classify`.
#[derive(ValueEnum, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ClassifyFormat {
    /// Human-readable per-exhibit semantic classification table.
    #[default]
    Stylish,
    /// Full cumulative `Caseload` JSON envelope.
    Json,
    /// Tab-separated `<exhibit>\t<semantic_class>\t<matched|unmatched>\t<score>` rows.
    Compact,
}

/// Shared `--classify-threshold` and `--classify-concurrency` CLI flags flattened into `classify`
/// and downstream Adjudication Track subcommands (`docket`, `admit`, `vet`, `audit`).
#[derive(Args, Debug, Clone, Default, PartialEq)]
pub struct ClassifyStageArgs {
    /// Semantic classification decision threshold in `[0.0, 1.0]` (when omitted, falls back to `CANON_CLERK_CLASSIFY_THRESHOLD`, `nodes.classify.threshold`, then `0.5`).
    #[arg(
        long = "classify-threshold",
        value_name = "FLOAT",
        allow_hyphen_values = true,
        help_heading = "Classify Options",
        help = "Semantic classification threshold in [0.0, 1.0] (default: 0.5; fallback env: CANON_CLERK_CLASSIFY_THRESHOLD)"
    )]
    pub classify_threshold: Option<f64>,

    /// Maximum concurrent in-flight per-exhibit `classify` calls (when omitted, falls back to `CANON_CLERK_CLASSIFY_CONCURRENCY`, `nodes.classify.concurrency`, then the active model's profile default).
    #[arg(
        long = "classify-concurrency",
        value_name = "COUNT",
        help_heading = "Classify Options",
        help = "Maximum concurrent in-flight per-exhibit classify calls (fallback env: CANON_CLERK_CLASSIFY_CONCURRENCY)"
    )]
    pub classify_concurrency: Option<usize>,
}

impl Eq for ClassifyStageArgs {}

/// Closure-scoped `--classify-model` argument group for `canon-clerk classify`.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct ClassifyNodeModelArgs {
    /// Canonical `<provider>:<model>` override for `classify` (when omitted, falls back to `CANON_CLERK_CLASSIFY_MODEL`, `nodes.classify.model`, then the active provider's default discriminator).
    #[arg(
        long = "classify-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for classify (fallback env: CANON_CLERK_CLASSIFY_MODEL)"
    )]
    pub classify_model: Option<String>,

    #[arg(long = "screen-model", hide = true, allow_hyphen_values = true)]
    pub rejected_screen_model: Option<String>,
    #[arg(long = "apprise-model", hide = true, allow_hyphen_values = true)]
    pub rejected_apprise_model: Option<String>,
    #[arg(long = "docket-model", hide = true, allow_hyphen_values = true)]
    pub rejected_docket_model: Option<String>,
    #[arg(long = "admit-model", hide = true, allow_hyphen_values = true)]
    pub rejected_admit_model: Option<String>,
    #[arg(long = "vet-model", hide = true, allow_hyphen_values = true)]
    pub rejected_vet_model: Option<String>,
    #[arg(long = "audit-model", hide = true, allow_hyphen_values = true)]
    pub rejected_audit_model: Option<String>,
}

impl ClassifyNodeModelArgs {
    /// Validates closure scoping and returns the map of explicit node model overrides.
    ///
    /// # Errors
    ///
    /// Returns a usage [`CliError`] (exit code `2`) if any out-of-closure `--<node>-model` flag
    /// (`--screen-model`, `--apprise-model`, `--docket-model`, `--admit-model`, `--vet-model`, or
    /// `--audit-model`) is supplied.
    pub fn resolve_node_models(&self) -> Result<BTreeMap<HeuristicNode, String>, CliError> {
        for (flag, val) in [
            ("--screen-model", &self.rejected_screen_model),
            ("--apprise-model", &self.rejected_apprise_model),
            ("--docket-model", &self.rejected_docket_model),
            ("--admit-model", &self.rejected_admit_model),
            ("--vet-model", &self.rejected_vet_model),
            ("--audit-model", &self.rejected_audit_model),
        ] {
            reject_out_of_closure_model_flag(
                flag,
                val,
                "classify",
                "`--classify-model <PROVIDER:MODEL>`",
            )?;
        }
        let mut map = BTreeMap::new();
        insert_opt(&mut map, HeuristicNode::Classify, &self.classify_model);
        Ok(map)
    }

    /// Returns `true` when `--classify-model` was explicitly supplied.
    pub fn has_overrides(&self) -> bool {
        self.classify_model.is_some()
    }
}

/// Command-line arguments for `canon-clerk classify`.
#[derive(Args, Debug, Clone, Default, PartialEq)]
#[command(
    about = "Semantic exhibit classification: score documents against built-in and scoped semantic-class genres",
    long_about = "Semantic Exhibit Classification stage of the Caseload DAG (Adjudication Track). Runs standalone over [intake, configure, classify] scoring each target against the built-in canons/semantic-classes.yaml vocabulary plus any visible <scope>/.canons/semantic-classes.yaml catalogs, or in pipeline mode when supplied an upstream --caseload with .discovery populated.",
    after_help = CLASSIFY_EXAMPLES
)]
pub struct ClassifyArgs {
    #[command(flatten)]
    pub filing: FilingSourceArgs,

    #[command(flatten)]
    pub rejected_github_issue: RejectedGithubIssueArgs,

    /// Optional repeatable semantic-class filter for standalone mode (e.g. `--classify-semantic-class diataxis:tutorial`; evaluates each requested slug on targets whose enclosing scope defines it in `canons/semantic-classes.yaml` or `<scope>/.canons/semantic-classes.yaml`, and ignored in pipeline mode).
    #[arg(
        long = "classify-semantic-class",
        value_name = "SLUG",
        help_heading = "Classify Options",
        help = "Restrict standalone classification to specific canonical semantic-class slugs (repeatable)"
    )]
    pub semantic_classes: Vec<String>,

    #[command(flatten)]
    pub stage: ClassifyStageArgs,

    #[command(flatten)]
    pub rejected_unqualified: RejectedUnqualifiedTuningArgs,

    #[command(flatten)]
    pub provider_config: ProviderConfigArgs,

    #[command(flatten)]
    pub node_models: ClassifyNodeModelArgs,

    #[command(flatten)]
    pub transport: ProviderTransportArgs,

    /// Output format (`stylish`, `json`, or `compact`).
    #[arg(
        long = "format",
        value_enum,
        default_value_t = ClassifyFormat::Stylish,
        help_heading = "Output Options",
        help = "Output presentation format"
    )]
    pub format: ClassifyFormat,

    #[command(flatten)]
    pub caseload_io: CaseloadIoArgs,
}

impl Eq for ClassifyArgs {}

/// Resolves `--classify-threshold` via `CLI > CANON_CLERK_CLASSIFY_THRESHOLD > nodes.classify.threshold > 0.5`.
///
/// # Errors
///
/// Returns a usage [`CliError`] (exit code `2`) when the environment variable cannot be parsed as
/// a float or the resolved threshold is non-finite or outside `[0.0, 1.0]`.
pub(crate) fn resolve_classify_threshold(
    cli_val: Option<f64>,
    env_map: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
) -> Result<f64, CliError> {
    let raw = if let Some(v) = cli_val {
        v
    } else if let Some(env_raw) = env_map.get(ENV_CLASSIFY_THRESHOLD) {
        env_raw.trim().parse::<f64>().map_err(|_| {
            CliError::usage(format!(
                "Invalid `{ENV_CLASSIFY_THRESHOLD}` value '{env_raw}': expected a float in [0.0, 1.0].\n  \
                 Hint: Pass `--classify-threshold 0.50` or set `{ENV_CLASSIFY_THRESHOLD}=0.50`."
            ))
        })?
    } else if let Some(stored_val) = stored
        .and_then(|s| s.nodes.get(&HeuristicNode::Classify))
        .and_then(|n| n.threshold)
    {
        stored_val
    } else {
        DEFAULT_CLASSIFY_THRESHOLD
    };
    normalize_classification_score(raw).map_err(|detail| {
        CliError::usage(format!(
            "Invalid `--classify-threshold`: {detail}.\n  \
             Hint: Pass a float in [0.0, 1.0], e.g. `--classify-threshold 0.50`."
        ))
    })
}

/// Resolves `--classify-concurrency` via `CLI > CANON_CLERK_CLASSIFY_CONCURRENCY > nodes.classify.concurrency > profile default`.
///
/// # Errors
///
/// Returns a usage [`CliError`] (exit code `2`) when the environment variable cannot be parsed as
/// a positive integer or the resolved concurrency is `0`.
pub(crate) fn resolve_classify_concurrency(
    cli_val: Option<usize>,
    env_map: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
    model_specifier: &str,
) -> Result<NonZeroUsize, CliError> {
    let val = if let Some(v) = cli_val {
        v
    } else if let Some(env_raw) = env_map.get(ENV_CLASSIFY_CONCURRENCY) {
        env_raw.trim().parse::<usize>().map_err(|_| {
            CliError::usage(format!(
                "Invalid `{ENV_CLASSIFY_CONCURRENCY}` value '{env_raw}': expected an integer >= 1.\n  \
                 Hint: Pass `--classify-concurrency 4` or set `{ENV_CLASSIFY_CONCURRENCY}=4`."
            ))
        })?
    } else if let Some(stored_val) = stored
        .and_then(|s| s.nodes.get(&HeuristicNode::Classify))
        .and_then(|n| n.concurrency)
    {
        stored_val
    } else {
        default_concurrency_for_model(model_specifier, DEFAULT_CLASSIFY_MAX_CONCURRENT_CALLS)
    };
    NonZeroUsize::new(val).ok_or_else(|| {
        CliError::usage(
            "Invalid `--classify-concurrency`: must be an integer >= 1.\n  \
             Hint: Pass a positive integer such as `--classify-concurrency 4`.",
        )
    })
}
