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

//! CLI driving adapter for `canon-clerk classify` and shared lazy pipeline `classify` runner
//! (`docs/architecture/nodes/classify.md` §5).

mod args;
mod render;

pub use args::{ClassifyArgs, ClassifyFormat, ClassifyNodeModelArgs, ClassifyStageArgs};

use crate::caseload::{Caseload, HeuristicNode};
use crate::classify::{
    ClassifyError, ClassifyOptions, execute_classify, needs_pipeline_classification,
};
use crate::cli::CliError;
use crate::cli::closure::{ClosureBackend, materialize_closure_snapshot};
use crate::cli::io::{ensure_stage_stdin, read_caseload_operand};
use crate::cli::node_args::UnqualifiedTuningHints;
use crate::cli::runners::{
    build_live_model_provider, load_optional_host_stored_config, resolve_closure_branch_b_options,
    run_branch_a_intake, run_branch_b_configure,
};
use crate::configure::{ConfigureScope, StoredConfig, can_fast_forward_existing_config};
use crate::discover::WorkspaceSnapshot;
use crate::provider::StructuredModelProvider;
use crate::telemetry::{PipelineStage, TelemetrySession};
use args::{resolve_classify_concurrency, resolve_classify_threshold};
use render::render_classify_output;
use std::collections::BTreeMap;
use std::env;
use std::io::{Read, Write};

pub(crate) fn map_classify_error(err: ClassifyError) -> CliError {
    match err {
        ClassifyError::InvalidThreshold { .. } => CliError::usage(format!(
            "{err}\n  Hint: Pass `--classify-threshold <FLOAT>` in [0.0, 1.0] (e.g. `--classify-threshold 0.50`) or set `CANON_CLERK_CLASSIFY_THRESHOLD`."
        )),
        ClassifyError::UnknownSemanticClass { .. } => CliError::usage(format!(
            "{err}\n  Hint: Pass a canonical `<axis>:<slug>` from `canons/semantic-classes.yaml` via `--semantic-class <SLUG>` (or omit `--semantic-class` to score all built-in classes)."
        )),
        ClassifyError::MissingIntake => CliError::usage(format!(
            "{err}\n  Hint: Pass target file paths (`canon-clerk classify README.md`), pipe a diff (`--diff -`), or supply an upstream `--caseload <PATH|->` produced by `canon-clerk intake`."
        )),
        ClassifyError::UnsupportedGenerativeModel { .. } => CliError::usage(format!(
            "{err}\n  Hint: Override the classify model with `--classify-model <PROVIDER:MODEL>` or `CANON_CLERK_CLASSIFY_MODEL`."
        )),
        ClassifyError::Discovery(d) => CliError::usage(format!(
            "{d}\n  Hint: Verify target file paths or `--diff` / `--workspace-state` inputs and retry `canon-clerk classify`."
        )),
        ClassifyError::Provider(p) => CliError::usage(format!(
            "{p}\n  Hint: Check provider credentials (e.g. `GEMINI_API_KEY`), endpoint configuration (`--provider`, `--classify-model`), or retry settings (`--timeout`, `--max-retries`)."
        )),
    }
}

/// Shared lazy pipeline `classify` runner invoked between `validate`+`configure` and `docket`
/// across `docket`, `admit`, `vet`, and `audit`.
///
/// No-ops cleanly at zero cost when `caseload.discovery.pending_semantic` is empty.
#[allow(
    clippy::too_many_arguments,
    reason = "Internal stage helper threading CLI stage args, env, stored config, timeout, workspace, backend, provider, and telemetry"
)]
pub(crate) fn run_lazy_pipeline_classify(
    caseload: Caseload,
    stage_args: &ClassifyStageArgs,
    env_map: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
    timeout: std::time::Duration,
    workspace: &WorkspaceSnapshot,
    backend: &ClosureBackend<'_>,
    provider: &dyn StructuredModelProvider,
    telemetry: &TelemetrySession,
) -> Result<Caseload, CliError> {
    if !needs_pipeline_classification(&caseload) {
        return Ok(caseload);
    }
    let workspace_root = match backend {
        ClosureBackend::LiveDisk { workspace_root } => Some(*workspace_root),
        ClosureBackend::Hermetic { .. } => None,
    };
    let threshold = resolve_classify_threshold(stage_args.classify_threshold, env_map, stored)?;
    let model = caseload
        .config
        .as_ref()
        .and_then(|cfg| cfg.nodes.get(&HeuristicNode::Classify))
        .map(|node| node.model.clone())
        .unwrap_or_else(|| crate::caseload::DEFAULT_GOOGLE_DISCRIMINATOR_MODEL.to_string());
    let concurrency =
        resolve_classify_concurrency(stage_args.classify_concurrency, env_map, stored, &model)?;

    let opts = ClassifyOptions {
        model,
        threshold,
        concurrency,
        timeout,
        semantic_classes: Vec::new(),
    };

    telemetry.run_stage(PipelineStage::Classify, |scope| {
        let instrumented = scope.instrument_provider(provider);
        execute_classify(&opts, caseload, workspace, workspace_root, &instrumented)
            .map_err(map_classify_error)
    })
}

/// Live entry point for `canon-clerk classify` wired from `src/cli/mod.rs`.
///
/// # Errors
///
/// Returns [`CliError`] on usage/flag errors (exit code `2`), missing filing sources, invalid
/// provider configuration or credentials, model provider failures, or workspace I/O errors (exit code `1`).
pub fn run_classify_live_with_telemetry(
    args: &ClassifyArgs,
    reader: &mut dyn Read,
    writer: &mut dyn Write,
    telemetry: &TelemetrySession,
) -> Result<(), CliError> {
    let env_map: BTreeMap<String, String> = env::vars().collect();
    let cwd = env::current_dir().map_err(|err| {
        CliError::runtime(format!("Failed to determine working directory: {err}"))
    })?;
    run_classify_impl(
        args,
        &env_map,
        &ClosureBackend::LiveDisk {
            workspace_root: &cwd,
        },
        reader,
        writer,
        telemetry,
    )
}

/// Hermetic entry point for testing `canon-clerk classify` with an in-memory snapshot and mock provider.
///
/// # Errors
///
/// Returns [`CliError`] on usage/flag errors (exit code `2`), missing filing sources, invalid
/// configuration, or injected provider failures.
pub fn run_classify_with_snapshot_and_provider(
    args: &ClassifyArgs,
    env_map: &BTreeMap<String, String>,
    workspace: &WorkspaceSnapshot,
    provider: &dyn StructuredModelProvider,
    reader: &mut dyn Read,
    writer: &mut dyn Write,
    telemetry: &TelemetrySession,
) -> Result<(), CliError> {
    run_classify_impl(
        args,
        env_map,
        &ClosureBackend::Hermetic {
            workspace,
            provider,
        },
        reader,
        writer,
        telemetry,
    )
}

fn resolve_classify_intake(
    args: &ClassifyArgs,
    reader: &mut dyn Read,
    telemetry: &TelemetrySession,
) -> Result<Caseload, CliError> {
    let incoming_caseload = read_caseload_operand(args.caseload_io.caseload.as_deref(), reader)?;
    let has_filing =
        !args.filing.targets.is_empty() || args.filing.diff.is_some() || args.filing.all_targets;
    if !has_filing
        && incoming_caseload
            .as_ref()
            .is_none_or(|c| c.intake.is_none())
    {
        return Err(CliError::usage(
            "No filing source provided for `classify`.\n  \
             Hint: Pass target file paths (`canon-clerk classify README.md docs/`), \
             pipe a diff (`--diff -`), or supply an upstream `--caseload <PATH|->`.",
        ));
    }
    match incoming_caseload {
        Some(c) if c.intake.is_some() && !has_filing => Ok(c),
        other => run_branch_a_intake(&args.filing, other, reader, telemetry),
    }
}

fn run_classify_impl(
    args: &ClassifyArgs,
    env_map: &BTreeMap<String, String>,
    backend: &ClosureBackend<'_>,
    reader: &mut dyn Read,
    writer: &mut dyn Write,
    telemetry: &TelemetrySession,
) -> Result<(), CliError> {
    args.rejected_github_issue
        .validate_contentious("classify")?;
    args.rejected_unqualified
        .validate(&UnqualifiedTuningHints {
            subcommand: "classify",
            threshold_hint: "`--classify-threshold <FLOAT>`",
            model_hint: "`--classify-model <PROVIDER:MODEL>`",
            batch_hint: Some("(`classify` does not use `--*-batch-size`)"),
            concurrency_hint: "`--classify-concurrency <COUNT>`",
        })?;
    let node_models = args.node_models.resolve_node_models()?;
    let empty_canons = crate::cli::args::CanonSelectionArgs::default();
    ensure_stage_stdin(&args.filing, &empty_canons, &args.caseload_io)?;
    let mut caseload = resolve_classify_intake(args, reader, telemetry)?;

    let stored_config = load_optional_host_stored_config(env_map)?;
    let threshold = resolve_classify_threshold(
        args.stage.classify_threshold,
        env_map,
        stored_config.as_ref(),
    )?;

    let configure_options = resolve_closure_branch_b_options(
        &args.provider_config,
        node_models,
        ConfigureScope::closure([HeuristicNode::Classify]),
        stored_config,
        env_map,
    )?;
    let stored_ref = configure_options.stored_config.as_ref();
    let retry_policy = args.transport.resolve_retry_policy(env_map, stored_ref)?;

    if !can_fast_forward_existing_config(&configure_options, caseload.config.as_ref()) {
        caseload = run_branch_b_configure(&configure_options, Some(caseload), telemetry)?;
    }

    let cfg_snapshot = caseload.config.clone().unwrap_or_default();
    let model = cfg_snapshot
        .model_for(HeuristicNode::Classify)
        .unwrap_or(crate::caseload::DEFAULT_GOOGLE_DISCRIMINATOR_MODEL)
        .to_string();
    let timeout = args
        .transport
        .resolve_timeout_for_model(env_map, stored_ref, &model)?;
    let concurrency =
        resolve_classify_concurrency(args.stage.classify_concurrency, env_map, stored_ref, &model)?;

    let (owned_snapshot, _resolved_inline) =
        materialize_closure_snapshot(backend, &empty_canons, reader, &caseload)?;
    let workspace_root = match backend {
        ClosureBackend::LiveDisk { workspace_root } => Some(*workspace_root),
        ClosureBackend::Hermetic { .. } => None,
    };

    let live_provider;
    let provider_ref: &dyn StructuredModelProvider = match backend {
        ClosureBackend::Hermetic { provider, .. } => *provider,
        ClosureBackend::LiveDisk { .. } => {
            live_provider =
                build_live_model_provider(&configure_options, &cfg_snapshot, retry_policy)?;
            &live_provider
        }
    };

    let opts = ClassifyOptions {
        model,
        threshold,
        concurrency,
        timeout,
        semantic_classes: args.semantic_classes.clone(),
    };

    let final_caseload = telemetry.run_stage(PipelineStage::Classify, |scope| {
        let instrumented = scope.instrument_provider(provider_ref);
        execute_classify(
            &opts,
            caseload,
            &owned_snapshot,
            workspace_root,
            &instrumented,
        )
        .map_err(map_classify_error)
    })?;

    let effective_format = if args.caseload_io.json {
        ClassifyFormat::Json
    } else {
        args.format
    };
    render_classify_output(
        &final_caseload,
        effective_format,
        args.caseload_io.output_caseload.as_deref(),
        writer,
    )
}
