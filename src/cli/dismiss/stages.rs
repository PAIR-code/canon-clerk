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

//! Stage execution helpers for `canon-clerk dismiss` cascade closure.

use super::render::{emit_dismiss_output, finish_dismiss_short_circuit, make_watermarks};
use super::steps::{run_dismiss_admit_step, run_dismiss_docket_step};
use super::{DismissArgs, resolve_dismiss_concurrency};
use crate::admit::AdmitOptions;
use crate::caseload::{
    Caseload, CaseloadDismissal, CaseloadEvidence, DEFAULT_GOOGLE_DISCRIMINATOR_MODEL,
    HeuristicNode,
};
use crate::cli::CliError;
use crate::cli::admit::guards::{resolve_admit_concurrency, resolve_admit_threshold};
use crate::cli::closure::{
    ClosureBackend, is_provider_changed, materialize_closure_snapshot, resolve_cascade_discover,
    resolve_cascade_intake, resolve_closure_validate,
};
use crate::cli::docket::guards::{
    resolve_docket_batch_size, resolve_docket_concurrency, resolve_docket_threshold,
};
use crate::cli::hydration::{
    materialize_base_workspace_references, populate_live_case_and_reference_snapshots,
};
use crate::cli::io::ensure_stage_stdin;
use crate::cli::node_args::{UnqualifiedTuningHints, check_retired_tuning_env_vars};
use crate::cli::provenance::StageDisposition;
use crate::cli::runners::{
    build_live_model_provider, resolve_closure_branch_b_options, run_branch_b_configure,
};
use crate::configure::{ConfigureScope, StoredConfig, can_fast_forward_existing_config};
use crate::discover::WorkspaceSnapshot;
use crate::dismiss::{DismissOptions, execute_dismiss};
use crate::docket::DocketOptions;
use crate::provider::StructuredModelProvider;
use crate::telemetry::{PipelineStage, TelemetrySession};
use std::collections::BTreeMap;
use std::io::{Read, Write};

pub(super) struct DismissPrefixState {
    pub(super) intake: StageDisposition,
    pub(super) discover: StageDisposition,
    pub(super) validate: StageDisposition,
    pub(super) total_workspace_canons: Option<usize>,
    pub(super) docket_threshold: f64,
    pub(super) admit_threshold: f64,
}

fn validate_dismiss_cli_args(
    args: &DismissArgs,
    env: &BTreeMap<String, String>,
) -> Result<(), CliError> {
    args.rejected_github_issue.validate_contentious("dismiss")?;
    args.rejected_unqualified
        .validate(&UnqualifiedTuningHints {
            subcommand: "dismiss",
            threshold_hint: "`--admit-threshold <FLOAT>` or `--docket-threshold <FLOAT>`",
            model_hint: "`--dismiss-model <PROVIDER:MODEL>`, `--admit-model <PROVIDER:MODEL>`, or `--docket-model <PROVIDER:MODEL>`",
            batch_hint: Some("`--docket-batch-size <COUNT>`"),
            concurrency_hint: "`--dismiss-concurrency <COUNT>`, `--admit-concurrency <COUNT>`, or `--docket-concurrency <COUNT>`",
        })?;
    check_retired_tuning_env_vars(env)?;
    ensure_stage_stdin(&args.filing, &args.canons, &args.caseload)
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal CLI cascade driver threading dismiss args, env, stored config, backend, stdio, and telemetry"
)]
pub(super) fn run_dismiss_inner(
    args: &DismissArgs,
    env: &BTreeMap<String, String>,
    stored_config: Option<StoredConfig>,
    backend: &ClosureBackend<'_>,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    validate_dismiss_cli_args(args, env)?;

    let incoming = args.caseload.read_caseload(stdin)?;
    let intake_opts = args
        .filing
        .resolve_intake_options_with_env(stdin, env)?
        .intake;
    if !intake_opts.has_designated_source() && incoming.as_ref().is_none_or(|c| c.intake.is_none())
    {
        return Err(CliError::usage(
            "No filing source provided for `dismiss`.\n  \
             Hint: Pipe a diff via standard input ('--diff -'), specify target paths ('src/...', '-', '--all-targets'), \
             or pass an upstream caseload ('--caseload <PATH|->') with '.intake' populated.",
        ));
    }

    let (caseload_after_intake, intake_disp, intake_changed) =
        resolve_cascade_intake("dismiss", &intake_opts, incoming, telemetry)?;
    let (mut snapshot, inline_canons) =
        materialize_closure_snapshot(backend, &args.canons, stdin, &caseload_after_intake)?;
    let total_workspace_canons = Some(snapshot.canons.len());
    let (caseload_after_discover, discover_disp) = resolve_cascade_discover(
        &args.canons,
        &inline_canons,
        caseload_after_intake,
        &snapshot,
        intake_changed,
        telemetry,
    )?;

    let docket_threshold =
        resolve_docket_threshold(args.docket_threshold, env, stored_config.as_ref())?;
    let admit_threshold =
        resolve_admit_threshold(args.admit_threshold, env, stored_config.as_ref())?;

    let prefix = DismissPrefixState {
        intake: intake_disp,
        discover: discover_disp,
        validate: StageDisposition::SkippedZeroCandidates,
        total_workspace_canons,
        docket_threshold,
        admit_threshold,
    };

    if caseload_after_discover
        .discovery
        .as_ref()
        .is_some_and(|d| d.candidate_canons.is_empty())
    {
        return finish_dismiss_short_circuit(
            args,
            &caseload_after_discover,
            DismissPrefixState {
                discover: StageDisposition::ZeroCandidateShortCircuit,
                ..prefix
            },
            StageDisposition::SkippedZeroCandidates,
            stdout,
            telemetry,
        );
    }

    let (caseload_after_validate, validate_disp) =
        resolve_closure_validate(caseload_after_discover, &snapshot, telemetry)?;
    let prefix = DismissPrefixState {
        validate: validate_disp,
        ..prefix
    };
    if caseload_after_validate
        .validation
        .as_ref()
        .is_some_and(|v| v.has_errors)
    {
        let _ = finish_dismiss_short_circuit(
            args,
            &caseload_after_validate,
            DismissPrefixState {
                validate: StageDisposition::ValidationFailed,
                ..prefix
            },
            StageDisposition::SkippedValidationFailed,
            stdout,
            telemetry,
        );
        return Err(CliError::runtime(
            "One or more candidate canons failed static validation.\n  \
             Hint: Run `canon-clerk validate` to inspect and resolve the invalid canon definitions before re-running `canon-clerk dismiss`.",
        ));
    }

    configure_and_run_dismiss_cascade(
        args,
        env,
        stored_config,
        caseload_after_validate,
        &mut snapshot,
        backend,
        prefix,
        stdout,
        telemetry,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal configure-and-dispatch helper for dismiss cascade closure"
)]
fn configure_and_run_dismiss_cascade(
    args: &DismissArgs,
    env: &BTreeMap<String, String>,
    stored_config: Option<StoredConfig>,
    mut caseload: Caseload,
    snapshot: &mut WorkspaceSnapshot,
    backend: &ClosureBackend<'_>,
    prefix: DismissPrefixState,
    stdout: &mut dyn Write,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    let provider_changed =
        is_provider_changed(args.provider.provider.as_deref(), caseload.config.as_ref());
    let docket_pre = caseload.docket.is_some()
        && args.docket_threshold.is_none()
        && args.models.docket_model.is_none()
        && !provider_changed;
    let evidence_pre = caseload.evidence.is_some()
        && args.admit_threshold.is_none()
        && args.models.admit_model.is_none()
        && docket_pre;

    materialize_base_workspace_references(&caseload, snapshot, backend)?;

    let mut required_nodes = Vec::new();
    if !docket_pre && !evidence_pre {
        if crate::classify::needs_pipeline_classification(&caseload) {
            required_nodes.push(HeuristicNode::Classify);
        }
        required_nodes.push(HeuristicNode::Docket);
    }
    if !evidence_pre {
        required_nodes.push(HeuristicNode::Admit);
    }
    required_nodes.push(HeuristicNode::Dismiss);

    let configure_options = resolve_closure_branch_b_options(
        &args.provider,
        args.models.resolve_node_models()?,
        ConfigureScope::closure(required_nodes),
        stored_config,
        env,
    )?;
    let stored = configure_options.stored_config.as_ref();
    let retry_policy = args.transport.resolve_retry_policy(env, stored)?;
    let config_was_present =
        can_fast_forward_existing_config(&configure_options, caseload.config.as_ref());
    caseload.dismissal = None;
    caseload.vetting = None;
    caseload.verdict = None;

    let configured = run_branch_b_configure(&configure_options, Some(caseload), telemetry)?;
    let cfg_snapshot = configured.config.clone().unwrap_or_default();
    let live_instance;
    let active_provider: &dyn StructuredModelProvider = match backend {
        ClosureBackend::Hermetic { provider, .. } => *provider,
        ClosureBackend::LiveDisk { .. } => {
            live_instance =
                build_live_model_provider(&configure_options, &cfg_snapshot, retry_policy)?;
            &live_instance
        }
    };
    let configure_disp = if config_was_present {
        StageDisposition::PrePopulated
    } else {
        StageDisposition::Executed
    };
    let (docket_opts, admit_opts, dismiss_opts) =
        build_dismiss_stage_opts(args, env, stored, &cfg_snapshot, &prefix)?;

    let configured = if docket_pre || evidence_pre {
        configured
    } else {
        crate::cli::classify::run_lazy_pipeline_classify(
            configured,
            &args.classify,
            env,
            configure_options.stored_config.as_ref(),
            docket_opts.timeout,
            snapshot,
            backend,
            active_provider,
            telemetry,
        )?
    };

    execute_dismiss_spine(
        args,
        configured,
        configure_disp,
        (docket_pre, evidence_pre),
        (&docket_opts, &admit_opts, &dismiss_opts),
        prefix,
        snapshot,
        backend,
        active_provider,
        stdout,
        telemetry,
    )
}

fn build_dismiss_stage_opts(
    args: &DismissArgs,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
    cfg_snapshot: &crate::caseload::CaseloadConfig,
    prefix: &DismissPrefixState,
) -> Result<(DocketOptions, AdmitOptions, DismissOptions), CliError> {
    let explicit_docket_batch_size =
        resolve_docket_batch_size(args.docket_batch_size, env, stored)?;
    let docket_concurrency = resolve_docket_concurrency(args.docket_concurrency, env, stored)?;
    let admit_concurrency = resolve_admit_concurrency(args.admit_concurrency, env, stored)?;
    let dismiss_concurrency = resolve_dismiss_concurrency(args.dismiss_concurrency, env, stored)?;
    let explicit_timeout = args.transport.resolve_explicit_timeout(env, stored)?;
    let diff_head_lines = args.diff_context.resolve_diff_head_lines(env, stored)?;
    let docket_model = cfg_snapshot
        .model_for(HeuristicNode::Docket)
        .unwrap_or(DEFAULT_GOOGLE_DISCRIMINATOR_MODEL);
    let admit_model = cfg_snapshot
        .model_for(HeuristicNode::Admit)
        .unwrap_or(DEFAULT_GOOGLE_DISCRIMINATOR_MODEL);
    let dismiss_model = cfg_snapshot
        .model_for(HeuristicNode::Dismiss)
        .unwrap_or(DEFAULT_GOOGLE_DISCRIMINATOR_MODEL);
    Ok((
        DocketOptions {
            model: docket_model.to_string(),
            threshold: prefix.docket_threshold,
            timeout: explicit_timeout
                .unwrap_or_else(|| crate::provider::default_timeout_for_model(docket_model)),
            max_canons_per_call: explicit_docket_batch_size,
            max_concurrent_calls: docket_concurrency,
        },
        AdmitOptions {
            model: admit_model.to_string(),
            threshold: prefix.admit_threshold,
            timeout: explicit_timeout
                .unwrap_or_else(|| crate::provider::default_timeout_for_model(admit_model)),
            max_concurrent_calls: admit_concurrency,
            diff_head_lines,
        },
        DismissOptions {
            model: dismiss_model.to_string(),
            timeout: explicit_timeout
                .unwrap_or_else(|| crate::provider::default_timeout_for_model(dismiss_model)),
            max_concurrent_calls: dismiss_concurrency,
            diff_head_lines,
            ..DismissOptions::default()
        },
    ))
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal dismiss spine executing docket, admit, and dismiss stages with watermark reporting"
)]
fn execute_dismiss_spine(
    args: &DismissArgs,
    configured: Caseload,
    configure_disp: StageDisposition,
    pre: (bool, bool),
    stage_opts: (&DocketOptions, &AdmitOptions, &DismissOptions),
    prefix: DismissPrefixState,
    snapshot: &mut WorkspaceSnapshot,
    backend: &ClosureBackend<'_>,
    active_provider: &dyn StructuredModelProvider,
    stdout: &mut dyn Write,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    let (docket_pre, evidence_pre) = pre;
    let (docket_opts, admit_opts, dismiss_opts) = stage_opts;

    let (after_docket, docket_disp) = run_dismiss_docket_step(
        configured,
        evidence_pre || docket_pre,
        docket_opts,
        snapshot,
        active_provider,
        telemetry,
    )?;

    if !evidence_pre
        && after_docket
            .docket
            .as_ref()
            .is_some_and(|d| d.active_docket.is_empty())
    {
        let done = after_docket
            .with_evidence(CaseloadEvidence::default())
            .with_dismissal(CaseloadDismissal::default());
        telemetry.finish_pipeline();
        return emit_dismiss_output(
            args,
            &done,
            make_watermarks(
                &prefix,
                configure_disp,
                docket_disp,
                StageDisposition::SkippedEmptyDocket,
                StageDisposition::SkippedEmptyDocket,
            ),
            stdout,
        );
    }

    let (after_admit, admit_disp) = if evidence_pre {
        (after_docket, StageDisposition::PrePopulated)
    } else {
        run_dismiss_admit_step(
            after_docket,
            admit_opts,
            snapshot,
            backend,
            active_provider,
            telemetry,
        )?
    };

    if after_admit
        .evidence
        .as_ref()
        .is_some_and(|ev| ev.active_cases.is_empty())
    {
        let done = after_admit.with_dismissal(CaseloadDismissal::default());
        telemetry.finish_pipeline();
        return emit_dismiss_output(
            args,
            &done,
            make_watermarks(
                &prefix,
                configure_disp,
                docket_disp,
                admit_disp,
                StageDisposition::SkippedZeroEvidence,
            ),
            stdout,
        );
    }

    populate_live_case_and_reference_snapshots(
        &after_admit,
        snapshot,
        backend,
        dismiss_opts.diff_head_lines,
    )?;
    let after_dismiss = telemetry
        .run_stage(PipelineStage::Dismiss, |s| {
            execute_dismiss(
                dismiss_opts,
                after_admit,
                snapshot,
                &s.instrument_provider(active_provider),
            )
        })
        .map_err(|err| CliError::usage(err.to_string()))?;

    telemetry.finish_pipeline();
    emit_dismiss_output(
        args,
        &after_dismiss,
        make_watermarks(
            &prefix,
            configure_disp,
            docket_disp,
            admit_disp,
            StageDisposition::Executed,
        ),
        stdout,
    )
}
