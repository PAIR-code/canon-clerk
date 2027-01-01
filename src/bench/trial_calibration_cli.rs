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

//! Developer CLI driving adapter for `examples/trial_calibration.rs`
//! (`scripts/bench-trial-calibration.sh`).

use super::calibration_cli::CalibrationOutputFormat;
use super::trial_calibration::{
    DEFAULT_TRIAL_CALIBRATION_MANIFEST_PATH, DEFAULT_TRIAL_CALIBRATION_TIMEOUT,
    DEFAULT_TRIAL_CLEAR_THRESHOLD, DEFAULT_TRIAL_FAIL_THRESHOLD, ThresholdBand,
    TrialCalibrationManifest, TrialCalibrationOptions, TrialCalibrationReport,
    compute_trial_calibration_report, execute_trial_calibration, render_trial_calibration_markdown,
};
use crate::ProviderTransportArgs;
use crate::caseload::HeuristicNode;
use crate::cli::CliError;
use crate::cli::scheduler::feeders::{build_live_model_provider, load_optional_host_stored_config};
use crate::configure::{ConfigureOptions, ConfigureScope, execute_configure};
use clap::Parser;
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const TRIAL_CALIBRATION_AFTER_HELP: &str = "\
Examples:
  ./scripts/bench-trial-calibration.sh
  ./scripts/bench-trial-calibration.sh --clear-threshold 0.85 --fail-threshold 0.80 --output-json /tmp/trial-report.json
  ./scripts/bench-trial-calibration.sh --scores-json /tmp/trial-report.json --clear-threshold 0.90 --fail-threshold 0.85
  cat tests/fixtures/trial-calibration/manifest.yaml | ./scripts/bench-trial-calibration.sh -";

/// CLI arguments for the `trial` stage golden calibration harness.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "trial_calibration",
    about = "Evaluate affirmative-polarity trial-stage nouls and sub-span localization against the golden calibration dataset.",
    after_help = TRIAL_CALIBRATION_AFTER_HELP
)]
pub struct TrialCalibrationCli {
    /// Path to the golden labeled `trial` calibration manifest YAML, or `-` to read YAML from stdin.
    #[arg(default_value = DEFAULT_TRIAL_CALIBRATION_MANIFEST_PATH)]
    pub manifest: PathBuf,

    /// Optional path to a prior JSON `TrialCalibrationReport` (or `-` for stdin) to re-score offline
    /// without model calls. When omitted, executes live decision-model evaluation against the manifest.
    #[arg(long, help_heading = "Input Options")]
    pub scores_json: Option<PathBuf>,

    /// Optional explicit `<provider>:<model>` discriminator specifier overriding the vet decision model.
    /// When omitted, resolves via `CANON_CLERK_VET_MODEL`, host config, and provider defaults.
    #[arg(long, help_heading = "Model & Execution Options")]
    pub model: Option<String>,

    /// Optional provider override (`google`, `typesafe`, `local`).
    /// When omitted, resolves via `CANON_CLERK_PROVIDER`, host config, or the default provider.
    #[arg(long, help_heading = "Model & Execution Options")]
    pub provider: Option<String>,

    /// Affirmative `compliant` threshold in `[0.0, 1.0]` required to route a case to `cleared`.
    #[arg(long, default_value_t = DEFAULT_TRIAL_CLEAR_THRESHOLD, help_heading = "Evaluation Options")]
    pub clear_threshold: f64,

    /// Affirmative `violates` threshold in `[0.0, 1.0]` required to route a case to `failed`.
    #[arg(long, default_value_t = DEFAULT_TRIAL_FAIL_THRESHOLD, help_heading = "Evaluation Options")]
    pub fail_threshold: f64,

    /// Output format (`markdown` or `json`).
    #[arg(long, value_enum, default_value_t = CalibrationOutputFormat::Markdown, help_heading = "Output Options")]
    pub format: CalibrationOutputFormat,

    /// Shorthand for `--format json`.
    #[arg(long, help_heading = "Output Options")]
    pub json: bool,

    /// Optional file path to persist the full JSON calibration report in addition to stdout.
    /// When omitted, emits report output to stdout only without writing any file to disk.
    #[arg(long, help_heading = "Output Options")]
    pub output_json: Option<PathBuf>,
}

fn validate_threshold(flag: &str, value: f64) -> Result<(), CliError> {
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return Err(CliError::usage(format!(
            "invalid {flag} value `{value}`: must be a finite probability in [0.0, 1.0]\n  \
             Hint: Pass `{flag} 0.80` (a number between 0.0 and 1.0)."
        )));
    }
    Ok(())
}

fn run_live_trial_calibration(
    cli: &TrialCalibrationCli,
    cwd: &Path,
    manifest: &TrialCalibrationManifest,
    band: ThresholdBand,
) -> Result<TrialCalibrationReport, CliError> {
    let env_map: BTreeMap<String, String> = env::vars().collect();
    let stored_config = load_optional_host_stored_config(&env_map, Some(cwd))?;
    let mut node_model_overrides = BTreeMap::new();
    if let Some(ref model) = cli.model {
        node_model_overrides.insert(HeuristicNode::Vet, model.clone());
    }
    let configure_opts = ConfigureOptions {
        scope: ConfigureScope::closure([HeuristicNode::Vet]),
        provider: cli.provider.clone(),
        node_models: node_model_overrides,
        env: env_map.clone(),
        stored_config,
        ..ConfigureOptions::default()
    };
    let configured =
        execute_configure(&configure_opts, None).map_err(|err| CliError::usage(err.to_string()))?;
    let cfg = configured.config.unwrap_or_default();
    let resolved_model = cfg
        .nodes
        .get(&HeuristicNode::Vet)
        .map(|n| n.model.clone())
        .ok_or_else(|| {
            CliError::usage(
                "configure did not resolve a decision model\n  \
                 Hint: Pass `--model <PROVIDER:MODEL>` or `--provider <PROVIDER>`, or set `CANON_CLERK_VET_MODEL`."
                    .to_string(),
            )
        })?;
    let retry_policy = ProviderTransportArgs::default()
        .resolve_retry_policy(&env_map, configure_opts.stored_config.as_ref())?;
    let provider = build_live_model_provider(&configure_opts, &cfg, retry_policy)?;

    eprintln!(
        "[trial-calibration] Scoring {} golden cases using `{resolved_model}`...",
        manifest.cases.len()
    );

    let options = TrialCalibrationOptions {
        model: resolved_model,
        band,
        timeout: DEFAULT_TRIAL_CALIBRATION_TIMEOUT,
    };
    execute_trial_calibration(manifest, cwd, &options, &provider)
        .map_err(|err| CliError::runtime(err.to_string()))
}

fn load_trial_calibration_manifest(
    cwd: &Path,
    manifest_arg: &Path,
) -> Result<TrialCalibrationManifest, CliError> {
    if manifest_arg == Path::new("-") {
        let raw = io::read_to_string(io::stdin()).map_err(|err| {
            CliError::usage(format!(
                "failed to read trial calibration manifest from stdin: {err}\n  \
                 Hint: Pipe a valid YAML `cases:` manifest to stdin or pass a file path instead of `-`."
            ))
        })?;
        return TrialCalibrationManifest::parse(&raw).map_err(|err| {
            CliError::usage(format!(
                "{err}\n  Hint: Ensure stdin contains a valid YAML `cases:` manifest (see `{DEFAULT_TRIAL_CALIBRATION_MANIFEST_PATH}`)."
            ))
        });
    }
    let manifest_path = if manifest_arg.is_absolute() {
        manifest_arg.to_path_buf()
    } else {
        cwd.join(manifest_arg)
    };
    TrialCalibrationManifest::load(&manifest_path).map_err(|err| {
        CliError::usage(format!(
            "{err}\n  Hint: Pass a valid manifest path (default: `{DEFAULT_TRIAL_CALIBRATION_MANIFEST_PATH}`) or `-` to read from stdin."
        ))
    })
}

/// Runs the `trial` stage golden calibration CLI end-to-end and prints the report to stdout.
///
/// # Errors
///
/// Returns [`CliError`] on invalid flags, missing manifest or scores files, or provider errors.
pub fn run_trial_calibration_cli(cli: &TrialCalibrationCli) -> Result<(), CliError> {
    validate_threshold("--clear-threshold", cli.clear_threshold)?;
    validate_threshold("--fail-threshold", cli.fail_threshold)?;
    let band = ThresholdBand {
        clear_threshold: cli.clear_threshold,
        fail_threshold: cli.fail_threshold,
    };

    let cwd = env::current_dir()
        .map_err(|err| CliError::runtime(format!("failed to read current directory: {err}")))?;
    if cli.manifest == Path::new("-") && cli.scores_json.as_deref() == Some(Path::new("-")) {
        return Err(CliError::usage(
            "cannot read both `manifest` and `--scores-json` from stdin (`-`) simultaneously\n  \
             Hint: Pass a file path for one of the two inputs and `-` for at most one."
                .to_string(),
        ));
    }
    let manifest = load_trial_calibration_manifest(&cwd, &cli.manifest)?;

    let report = if let Some(ref scores_path) = cli.scores_json {
        let raw = if scores_path == Path::new("-") {
            io::read_to_string(io::stdin()).map_err(|err| {
                CliError::usage(format!(
                    "failed to read scores JSON from stdin: {err}\n  \
                     Hint: Pipe a valid `TrialCalibrationReport` JSON file to stdin or pass a file path via `--scores-json <PATH>`."
                ))
            })?
        } else {
            fs::read_to_string(scores_path).map_err(|err| {
                CliError::usage(format!(
                    "failed to read scores JSON '{}': {err}\n  \
                     Hint: Pass an existing report file via `--scores-json <PATH>` (or `-` for stdin), or omit `--scores-json` to run live calibration.",
                    scores_path.display()
                ))
            })?
        };
        let prior: TrialCalibrationReport = serde_json::from_str(&raw).map_err(|err| {
            CliError::usage(format!(
                "invalid trial calibration report JSON '{}': {err}\n  \
                 Hint: Supply a valid `TrialCalibrationReport` JSON file to `--scores-json <PATH>`.",
                scores_path.display()
            ))
        })?;
        compute_trial_calibration_report(&manifest, &prior.raw_scores, band, &prior.model)
    } else {
        run_live_trial_calibration(cli, &cwd, &manifest, band)?
    };

    if let Some(ref out_path) = cli.output_json {
        let serialized = serde_json::to_string_pretty(&report)
            .map_err(|err| CliError::runtime(format!("failed to serialize report JSON: {err}")))?;
        fs::write(out_path, format!("{serialized}\n")).map_err(|err| {
            CliError::runtime(format!(
                "failed to write JSON report '{}': {err}\n  \
                 Hint: Ensure the parent directory exists and is writable, or omit `--output-json` to write to stdout only.",
                out_path.display()
            ))
        })?;
    }

    let emit_json = cli.json || cli.format == CalibrationOutputFormat::Json;
    if emit_json {
        let serialized = serde_json::to_string_pretty(&report)
            .map_err(|err| CliError::runtime(format!("failed to serialize report JSON: {err}")))?;
        println!("{serialized}");
    } else {
        print!("{}", render_trial_calibration_markdown(&report));
    }

    Ok(())
}
