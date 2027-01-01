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

//! Developer CLI driving adapter for `examples/classify_calibration.rs`
//! (`scripts/bench-classify-calibration.sh`).

use super::calibration::{
    CalibrationManifest, CalibrationReport, DEFAULT_CALIBRATION_MANIFEST_PATH,
    compute_calibration_report, execute_classify_calibration, render_calibration_markdown,
};
use crate::ProviderTransportArgs;
use crate::caseload::HeuristicNode;
use crate::classify::{
    ClassifyOptions, DEFAULT_CLASSIFY_MAX_CONCURRENT_CALLS, DEFAULT_CLASSIFY_THRESHOLD,
};
use crate::cli::CliError;
use crate::cli::scheduler::feeders::{build_live_model_provider, load_optional_host_stored_config};
use crate::configure::{ConfigureOptions, ConfigureScope, execute_configure};
use crate::policy::SemanticClassCatalog;
use clap::{Parser, ValueEnum};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

/// Output format for semantic-class calibration reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CalibrationOutputFormat {
    Markdown,
    Json,
}

const CALIBRATION_AFTER_HELP: &str = "\
Examples:
  ./scripts/bench-classify-calibration.sh
  ./scripts/bench-classify-calibration.sh --semantic-class doc:spec --threshold 0.50
  ./scripts/bench-classify-calibration.sh --catalog /tmp/candidate.yaml --output-json /tmp/report.json
  ./scripts/bench-classify-calibration.sh --scores-json /tmp/report.json --threshold 0.60
  cat tests/fixtures/classify-calibration/manifest.yaml | ./scripts/bench-classify-calibration.sh -";

fn default_concurrency() -> NonZeroUsize {
    NonZeroUsize::new(DEFAULT_CLASSIFY_MAX_CONCURRENT_CALLS).unwrap_or(NonZeroUsize::MIN)
}

/// CLI arguments for the semantic-class golden calibration harness.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "classify_calibration",
    about = "Evaluate semantic-class definitions against the golden labeled calibration dataset.",
    after_help = CALIBRATION_AFTER_HELP
)]
pub struct ClassifyCalibrationCli {
    /// Path to the golden labeled calibration manifest YAML, or `-` to read YAML from stdin.
    #[arg(default_value = DEFAULT_CALIBRATION_MANIFEST_PATH)]
    pub manifest: PathBuf,

    /// Optional override path to a candidate `semantic-classes.yaml` catalog.
    /// When omitted, evaluates the compile-time embedded `canons/semantic-classes.yaml`.
    #[arg(long, help_heading = "Input Options")]
    pub catalog: Option<PathBuf>,

    /// Optional path to a prior JSON `CalibrationReport` to re-score offline without model calls.
    /// When omitted, executes live discriminative classification against the manifest exhibits.
    #[arg(long, help_heading = "Input Options")]
    pub scores_json: Option<PathBuf>,

    /// Optional explicit `<provider>:<model>` discriminator specifier overriding the classify node.
    /// When omitted, resolves via `CANON_CLERK_CLASSIFY_MODEL`, host config, and provider defaults.
    #[arg(long, help_heading = "Model & Execution Options")]
    pub model: Option<String>,

    /// Optional provider override (`google`, `typesafe`, `local`).
    /// When omitted, resolves via `CANON_CLERK_PROVIDER`, host config, or the default provider.
    #[arg(long, help_heading = "Model & Execution Options")]
    pub provider: Option<String>,

    /// Maximum concurrent per-exhibit model calls (`>= 1`).
    #[arg(long, default_value_t = default_concurrency(), help_heading = "Model & Execution Options")]
    pub concurrency: NonZeroUsize,

    /// Decision threshold in `[0.0, 1.0]` for precision/recall/F1 and confusion analysis.
    #[arg(long, default_value_t = DEFAULT_CLASSIFY_THRESHOLD, help_heading = "Evaluation Options")]
    pub threshold: f64,

    /// Narrow evaluation to one or more canonical semantic-class slugs.
    /// When omitted, evaluates every slug declared in the active catalog.
    #[arg(long = "semantic-class", help_heading = "Evaluation Options")]
    pub semantic_classes: Vec<String>,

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

fn load_calibration_manifest(
    cwd: &Path,
    manifest_arg: &Path,
) -> Result<CalibrationManifest, CliError> {
    if manifest_arg == Path::new("-") {
        let raw = io::read_to_string(io::stdin()).map_err(|err| {
            CliError::usage(format!(
                "failed to read calibration manifest from stdin: {err}\n  \
                 Hint: Pipe a valid YAML calibration manifest to stdin or pass a file path instead of `-`."
            ))
        })?;
        return CalibrationManifest::parse(&raw).map_err(|err| {
            CliError::usage(format!(
                "{err}\n  Hint: Ensure stdin contains a valid YAML `exhibits:` manifest (see `{DEFAULT_CALIBRATION_MANIFEST_PATH}`)."
            ))
        });
    }
    let manifest_path = if manifest_arg.is_absolute() {
        manifest_arg.to_path_buf()
    } else {
        cwd.join(manifest_arg)
    };
    CalibrationManifest::load(&manifest_path).map_err(|err| {
        CliError::usage(format!(
            "{err}\n  Hint: Pass a valid manifest path (default: `{DEFAULT_CALIBRATION_MANIFEST_PATH}`) or `-` to read from stdin."
        ))
    })
}

fn load_calibration_catalog(
    cwd: &Path,
    catalog_path: Option<&PathBuf>,
) -> Result<SemanticClassCatalog, CliError> {
    let Some(cat_path) = catalog_path else {
        return Ok(SemanticClassCatalog::embedded().clone());
    };
    let resolved = if cat_path.is_absolute() {
        cat_path.clone()
    } else {
        cwd.join(cat_path)
    };
    let raw = fs::read_to_string(&resolved).map_err(|err| {
        CliError::usage(format!(
            "failed to read catalog '{}': {err}\n  \
             Hint: Pass an existing readable YAML file via `--catalog <PATH>`, or omit `--catalog` to use the embedded catalog.",
            resolved.display()
        ))
    })?;
    SemanticClassCatalog::parse(&raw).map_err(|err| {
        CliError::usage(format!(
            "{err}\n  Hint: Fix the YAML syntax or slug definitions in `--catalog {}`, or omit `--catalog` to use the embedded catalog.",
            resolved.display()
        ))
    })
}

fn run_live_calibration(
    cli: &ClassifyCalibrationCli,
    cwd: &Path,
    manifest: &CalibrationManifest,
    catalog: &SemanticClassCatalog,
) -> Result<CalibrationReport, CliError> {
    let env_map: BTreeMap<String, String> = env::vars().collect();
    let stored_config = load_optional_host_stored_config(&env_map, Some(cwd))?;
    let mut node_model_overrides = BTreeMap::new();
    if let Some(ref model) = cli.model {
        node_model_overrides.insert(HeuristicNode::Classify, model.clone());
    }
    let configure_opts = ConfigureOptions {
        scope: ConfigureScope::closure([HeuristicNode::Classify]),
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
        .get(&HeuristicNode::Classify)
        .map(|n| n.model.clone())
        .ok_or_else(|| {
            CliError::usage(
                "configure did not resolve a classify model\n  \
                 Hint: Pass `--model <PROVIDER:MODEL>` (e.g. `--model google:gemini-decision-2`) or `--provider <PROVIDER>`, or set `CANON_CLERK_CLASSIFY_MODEL`."
                    .to_string(),
            )
        })?;
    let retry_policy = ProviderTransportArgs::default()
        .resolve_retry_policy(&env_map, configure_opts.stored_config.as_ref())?;
    let provider = build_live_model_provider(&configure_opts, &cfg, retry_policy)?;
    let workspace = manifest
        .load_workspace(cwd)
        .map_err(|err| CliError::runtime(err.to_string()))?;

    let slug_count = if cli.semantic_classes.is_empty() {
        catalog.slugs().count()
    } else {
        cli.semantic_classes.len()
    };
    eprintln!(
        "[calibration] Scoring {} exhibits across {slug_count} semantic classes using `{resolved_model}` (concurrency={})...",
        manifest.exhibits.len(),
        cli.concurrency.get()
    );

    let opts = ClassifyOptions {
        model: resolved_model,
        threshold: cli.threshold,
        concurrency: cli.concurrency,
        semantic_classes: cli.semantic_classes.clone(),
        ..ClassifyOptions::default()
    };
    execute_classify_calibration(manifest, catalog, &opts, &workspace, &provider)
        .map_err(|err| CliError::usage(err.to_string()))
}

/// Runs the semantic-class calibration CLI end-to-end and prints the report to stdout.
///
/// # Errors
///
/// Returns [`CliError`] on invalid arguments, missing files, invalid catalogs, or provider errors.
pub fn run_classify_calibration_cli(cli: &ClassifyCalibrationCli) -> Result<(), CliError> {
    let cwd = env::current_dir()
        .map_err(|err| CliError::runtime(format!("failed to read current directory: {err}")))?;
    let manifest = load_calibration_manifest(&cwd, &cli.manifest)?;
    let catalog = load_calibration_catalog(&cwd, cli.catalog.as_ref())?;

    let report = if let Some(ref scores_path) = cli.scores_json {
        let raw = fs::read_to_string(scores_path).map_err(|err| {
            CliError::usage(format!(
                "failed to read scores JSON '{}': {err}\n  \
                 Hint: Pass an existing report file via `--scores-json <PATH>` (generated with `--output-json <PATH>`), or omit `--scores-json` to run live calibration.",
                scores_path.display()
            ))
        })?;
        let prior: CalibrationReport = serde_json::from_str(&raw).map_err(|err| {
            CliError::usage(format!(
                "invalid calibration report JSON '{}': {err}\n  \
                 Hint: Supply a valid `CalibrationReport` JSON file to `--scores-json <PATH>` (produced by `--output-json <PATH>`), or omit `--scores-json` to run live calibration.",
                scores_path.display()
            ))
        })?;
        let slugs: Vec<String> = if cli.semantic_classes.is_empty() {
            catalog.slugs().map(str::to_string).collect()
        } else {
            cli.semantic_classes.clone()
        };
        compute_calibration_report(
            &manifest,
            &slugs,
            &prior.scores,
            cli.threshold,
            &prior.model,
        )
    } else {
        run_live_calibration(cli, &cwd, &manifest, &catalog)?
    };

    if let Some(ref out_path) = cli.output_json {
        let serialized = serde_json::to_string_pretty(&report)
            .map_err(|err| CliError::runtime(format!("failed to serialize report JSON: {err}")))?;
        fs::write(out_path, format!("{serialized}\n")).map_err(|err| {
            CliError::runtime(format!(
                "failed to write JSON report '{}': {err}",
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
        print!("{}", render_calibration_markdown(&report));
    }

    Ok(())
}
