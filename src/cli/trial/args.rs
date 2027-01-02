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

//! CLI argument definitions and output format enum for `canon-clerk trial`.

use crate::cli::args::{
    CanonSelectionArgs, CaseloadIoArgs, DiffContextArgs, FilingSourceArgs, ProviderConfigArgs,
    ProviderTransportArgs, RejectedGithubIssueArgs, SortOrder,
};
use crate::cli::node_args::{RejectedUnqualifiedTuningArgs, TrialNodeModelArgs};
use clap::{Args, ValueEnum};

const TRIAL_EXAMPLES: &str = "\
Examples:
  # Fast discriminative judgement & line-anchor localization on a unified diff:
  git diff origin/main | canon-clerk trial --diff -

  # Chain trial into audit only when failures require exegesis or escalations require full adjudication:
  git diff origin/main | canon-clerk trial --diff - --output-caseload caseload.json \\
    || canon-clerk audit --caseload caseload.json

  # Execute trial against an upstream vetted Caseload and emit canonical JSON:
  canon-clerk trial --caseload caseload-vet.json --json";

/// Output presentation format for `canon-clerk trial`.
#[derive(ValueEnum, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TrialFormat {
    /// Human-readable Pipeline Funnel Provenance receipt, Trial Gate summary, and failed/escalated cases.
    #[default]
    Stylish,
    /// Full cumulative `Caseload` JSON envelope.
    Json,
    /// Tab-separated (`<canon>\t<disposition>\t<violates>\t<compliant>\t<anchors>\t<summary>`) lines for failed/escalated cases.
    Compact,
}

/// Command-line arguments for `canon-clerk trial`.
#[derive(Args, Debug, Clone, Default, PartialEq)]
#[command(
    about = "Discriminative judgement & anchor localization between vet and audit",
    long_about = "Discriminative Trial stage of the Caseload DAG (Adjudication Track). Executes the guarded [intake, discover, validate, configure, docket, admit, dismiss, vet, trial] closure to clear high-confidence false alarms (`cleared`), localize confirmed violations (`failed`), and route ambiguous or `dismiss`-escalated cases (`escalated`) into `audit`.",
    after_help = TRIAL_EXAMPLES
)]
pub struct TrialArgs {
    #[command(flatten)]
    pub filing: FilingSourceArgs,

    #[command(flatten)]
    pub rejected_github_issue: RejectedGithubIssueArgs,

    #[command(flatten)]
    pub canons: CanonSelectionArgs,

    /// Affirmative `compliant` clearance threshold in `[0.0, 1.0]`; when omitted, falls back to `CANON_CLERK_TRIAL_CLEAR_THRESHOLD`, `nodes.trial.clearThreshold`, then `0.80`.
    #[arg(
        long = "trial-clear-threshold",
        value_name = "FLOAT",
        allow_hyphen_values = true,
        help_heading = "Trial Options",
        help = "Affirmative compliant clearance threshold in [0.0, 1.0] (default: 0.80; fallback env: CANON_CLERK_TRIAL_CLEAR_THRESHOLD)"
    )]
    pub trial_clear_threshold: Option<f64>,

    /// Affirmative `violates` failure threshold in `[0.0, 1.0]`; when omitted, falls back to `CANON_CLERK_TRIAL_FAIL_THRESHOLD`, `nodes.trial.failThreshold`, then `0.80`.
    #[arg(
        long = "trial-fail-threshold",
        value_name = "FLOAT",
        allow_hyphen_values = true,
        help_heading = "Trial Options",
        help = "Affirmative violates failure threshold in [0.0, 1.0] (default: 0.80; fallback env: CANON_CLERK_TRIAL_FAIL_THRESHOLD)"
    )]
    pub trial_fail_threshold: Option<f64>,

    /// Optional maximum concurrent in-flight per-case `trial` calls (`>= 1`); when omitted, falls back to `CANON_CLERK_TRIAL_CONCURRENCY`, `nodes.trial.concurrency`, then the stage default concurrency cap.
    #[arg(
        long = "trial-concurrency",
        value_name = "COUNT",
        help_heading = "Trial Options",
        help = "Maximum concurrent in-flight per-case trial calls (fallback env: CANON_CLERK_TRIAL_CONCURRENCY)"
    )]
    pub trial_concurrency: Option<usize>,

    /// Upstream prima facie compliance threshold in `[0.0, 1.0]`; when omitted, falls back to `CANON_CLERK_VET_THRESHOLD`, `nodes.vet.threshold`, then `0.80`.
    #[arg(
        long = "vet-threshold",
        value_name = "FLOAT",
        allow_hyphen_values = true,
        help_heading = "Vet Options",
        help = "Upstream prima facie compliance threshold in [0.0, 1.0] (fallback env: CANON_CLERK_VET_THRESHOLD)"
    )]
    pub vet_threshold: Option<f64>,

    /// Upstream maximum concurrent in-flight per-case `vet` calls (`>= 1`); when omitted, falls back to `CANON_CLERK_VET_CONCURRENCY`, `nodes.vet.concurrency`, then the stage default concurrency cap.
    #[arg(
        long = "vet-concurrency",
        value_name = "COUNT",
        help_heading = "Vet Options",
        help = "Maximum concurrent upstream vet calls (fallback env: CANON_CLERK_VET_CONCURRENCY)"
    )]
    pub vet_concurrency: Option<usize>,

    /// Upstream maximum concurrent in-flight per-case `dismiss` calls (`>= 1`); when omitted, falls back to `CANON_CLERK_DISMISS_CONCURRENCY`, `nodes.dismiss.concurrency`, then the stage default concurrency cap.
    #[arg(
        long = "dismiss-concurrency",
        value_name = "COUNT",
        help_heading = "Dismiss Options",
        help = "Maximum concurrent upstream dismiss calls (fallback env: CANON_CLERK_DISMISS_CONCURRENCY)"
    )]
    pub dismiss_concurrency: Option<usize>,

    /// Upstream evidentiary admissibility score threshold in `[0.0, 1.0]`; when omitted, falls back to `CANON_CLERK_ADMIT_THRESHOLD`, `nodes.admit.threshold`, then `0.50`.
    #[arg(
        long = "admit-threshold",
        value_name = "FLOAT",
        allow_hyphen_values = true,
        help_heading = "Admit Options",
        help = "Upstream evidentiary admissibility threshold in [0.0, 1.0] (fallback env: CANON_CLERK_ADMIT_THRESHOLD)"
    )]
    pub admit_threshold: Option<f64>,

    /// Upstream maximum concurrent in-flight per-case `admit` calls (`>= 1`); when omitted, falls back to `CANON_CLERK_ADMIT_CONCURRENCY`, `nodes.admit.concurrency`, then the stage default concurrency cap.
    #[arg(
        long = "admit-concurrency",
        value_name = "COUNT",
        help_heading = "Admit Options",
        help = "Maximum concurrent upstream admit calls (fallback env: CANON_CLERK_ADMIT_CONCURRENCY)"
    )]
    pub admit_concurrency: Option<usize>,

    /// Upstream subject-matter jurisdiction threshold in `[0.0, 1.0]`; when omitted, falls back to `CANON_CLERK_DOCKET_THRESHOLD`, `nodes.docket.threshold`, then `0.50`.
    #[arg(
        long = "docket-threshold",
        value_name = "FLOAT",
        allow_hyphen_values = true,
        help_heading = "Docket Options",
        help = "Upstream macro jurisdiction threshold in [0.0, 1.0] (fallback env: CANON_CLERK_DOCKET_THRESHOLD)"
    )]
    pub docket_threshold: Option<f64>,

    /// Upstream maximum candidate canons per `docket` call (`>= 1`); when omitted, falls back to `CANON_CLERK_DOCKET_BATCH_SIZE`, `nodes.docket.batchSize`, then the model-class default batch size.
    #[arg(
        long = "docket-batch-size",
        value_name = "COUNT",
        help_heading = "Docket Options",
        help = "Maximum candidate canons evaluated per upstream docket call (fallback env: CANON_CLERK_DOCKET_BATCH_SIZE)"
    )]
    pub docket_batch_size: Option<usize>,

    /// Upstream maximum concurrent in-flight `docket` batch calls (`>= 1`); when omitted, falls back to `CANON_CLERK_DOCKET_CONCURRENCY`, `nodes.docket.concurrency`, then the stage default concurrency cap.
    #[arg(
        long = "docket-concurrency",
        value_name = "COUNT",
        help_heading = "Docket Options",
        help = "Maximum concurrent upstream docket batch calls (fallback env: CANON_CLERK_DOCKET_CONCURRENCY)"
    )]
    pub docket_concurrency: Option<usize>,

    #[command(flatten)]
    pub classify: crate::cli::classify::ClassifyStageArgs,

    #[command(flatten)]
    pub provider: ProviderConfigArgs,

    #[command(flatten)]
    pub models: TrialNodeModelArgs,

    #[command(flatten)]
    pub transport: ProviderTransportArgs,

    #[command(flatten)]
    pub diff_context: DiffContextArgs,

    /// Output presentation format (default: `stylish`; `--json` forces `json`).
    #[arg(
        long,
        value_enum,
        default_value_t = TrialFormat::Stylish,
        help_heading = "Output & Caseload Options",
        help = "Output presentation format (default: stylish)"
    )]
    pub format: TrialFormat,

    /// Terminal presentation ordering for `stylish` and `compact` outputs (default: `canon`).
    #[arg(
        long,
        value_enum,
        default_value_t = SortOrder::Canon,
        help_heading = "Output & Caseload Options",
        help = "Ordering for stylish/compact outputs (default: canon)"
    )]
    pub sort: SortOrder,

    #[command(flatten)]
    pub caseload: CaseloadIoArgs,

    /// Emit verbose per-case cleared details and progress diagnostics.
    #[arg(short = 'v', long = "verbose", hide = true)]
    pub verbose: bool,

    #[command(flatten)]
    pub rejected_unqualified: RejectedUnqualifiedTuningArgs,
}

impl Eq for TrialArgs {}

impl TrialArgs {
    /// Returns the effective output format (`--json` takes precedence over `--format`).
    pub fn effective_format(&self) -> TrialFormat {
        if self.caseload.json {
            TrialFormat::Json
        } else {
            self.format
        }
    }
}
