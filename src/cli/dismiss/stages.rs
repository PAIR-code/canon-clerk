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

//! Thin CLI orchestration adapter delegating `canon-clerk dismiss` to `scheduler::adjudication`.

use super::DismissArgs;
use super::render::{emit_dismiss_output, finish_dismiss_short_circuit, make_watermarks};
use crate::caseload::Caseload;
use crate::cli::CliError;
use crate::cli::admit::guards::resolve_admit_threshold;
use crate::cli::docket::guards::resolve_docket_threshold;
use crate::cli::io::ensure_stage_stdin;
use crate::cli::node_args::{UnqualifiedTuningHints, check_retired_tuning_env_vars};
use crate::cli::provenance::StageDisposition;
use crate::cli::scheduler::adjudication::{
    AdjudicationOutcome, AdjudicationPlan, AdjudicationTarget, AdmitStageConfig,
    DismissStageConfig, DocketStageConfig, run_adjudication_cascade,
};
use crate::cli::scheduler::feeders::{
    CascadeDiscoverRequest, resolve_cascade_discover, resolve_cascade_intake,
    resolve_closure_validate,
};
use crate::cli::scheduler::{ClosureBackend, SchedulerContext, materialize_closure_snapshot};
use crate::configure::StoredConfig;
use crate::telemetry::TelemetrySession;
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

    let intake_res = resolve_cascade_intake("dismiss", &intake_opts, incoming, telemetry)?;
    let (mut snapshot, inline_canons) =
        materialize_closure_snapshot(backend, &args.canons, stdin, &intake_res.caseload)?;
    let total_workspace_canons = Some(snapshot.canons.len());
    let (caseload_after_discover, discover_disp) = resolve_cascade_discover(
        &CascadeDiscoverRequest {
            canons: &args.canons,
            inline_canons: &inline_canons,
            snapshot: &snapshot,
            intake_changed: intake_res.intake_changed,
        },
        intake_res.caseload,
        telemetry,
    )?;

    let docket_threshold =
        resolve_docket_threshold(args.docket_threshold, env, stored_config.as_ref())?;
    let admit_threshold =
        resolve_admit_threshold(args.admit_threshold, env, stored_config.as_ref())?;
    let prefix = DismissPrefixState {
        intake: intake_res.disposition,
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

    dispatch_dismiss_cascade(
        args,
        &prefix,
        caseload_after_validate,
        &mut snapshot,
        &SchedulerContext {
            env,
            stored_config,
            backend,
            telemetry,
        },
        stdout,
    )
}

fn dispatch_dismiss_cascade(
    args: &DismissArgs,
    prefix: &DismissPrefixState,
    caseload: Caseload,
    snapshot: &mut crate::discover::WorkspaceSnapshot,
    ctx: &SchedulerContext<'_>,
    stdout: &mut dyn Write,
) -> Result<Caseload, CliError> {
    let plan = build_dismiss_plan(args, prefix.docket_threshold, prefix.admit_threshold)?;
    let AdjudicationOutcome::Completed {
        caseload,
        dispositions,
    } = run_adjudication_cascade(&plan, caseload, snapshot, ctx)?
    else {
        return Err(CliError::runtime("Unexpected skip outcome on `dismiss`."));
    };
    ctx.telemetry.finish_pipeline();
    let wm = make_watermarks(
        prefix,
        dispositions.configure,
        dispositions.docket,
        dispositions.admit,
        dispositions.dismiss,
    );
    emit_dismiss_output(args, &caseload, wm, stdout)?;
    Ok(caseload)
}

fn build_dismiss_plan(
    args: &DismissArgs,
    docket_threshold: f64,
    admit_threshold: f64,
) -> Result<AdjudicationPlan<'_>, CliError> {
    Ok(AdjudicationPlan {
        target: AdjudicationTarget::Dismiss,
        provider: &args.provider,
        node_models: args.models.resolve_node_models()?,
        transport: &args.transport,
        diff_context: Some(&args.diff_context),
        classify: &args.classify,
        docket: DocketStageConfig {
            threshold: docket_threshold,
            batch_size: args.docket_batch_size,
            concurrency: args.docket_concurrency,
            has_cli_overrides: args.docket_threshold.is_some()
                || args.models.docket_model.is_some(),
        },
        admit: Some(AdmitStageConfig {
            threshold: admit_threshold,
            concurrency: args.admit_concurrency,
            has_cli_overrides: args.admit_threshold.is_some() || args.models.admit_model.is_some(),
        }),
        dismiss: Some(DismissStageConfig {
            concurrency: args.dismiss_concurrency,
            has_model_override: args.models.dismiss_model.is_some(),
        }),
        vet: None,
        audit: None,
    })
}
