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

//! Stage-prefixed flag validation, intent-required guard, and fast-forward predicates for `canon-clerk advise`.

use super::AdviseArgs;
use crate::caseload::{Caseload, HeuristicNode};
use crate::cli::CliError;
use crate::cli::apprise::guards::{
    resolve_apprise_batch_size, resolve_apprise_concurrency, resolve_apprise_threshold,
};
use crate::cli::apprise::render::AppriseThresholds;
use crate::cli::io::ensure_stage_stdin;
use crate::cli::scheduler::feeders::load_optional_host_stored_config;
use crate::cli::scheduler::has_provider_overrides;
use crate::cli::screen::resolve_screen_threshold;
use crate::configure::StoredConfig;
use crate::intake::IntakeOptions;
use std::collections::BTreeMap;

pub(super) fn validate_advise_preflight(
    args: &AdviseArgs,
    env: &BTreeMap<String, String>,
) -> Result<(Option<StoredConfig>, AppriseThresholds), CliError> {
    ensure_stage_prefixed_flags(args)?;
    args.provider.validate_thinking_flags()?;
    ensure_stage_stdin(&args.filing, &args.canons, &args.io)?;
    let stored_config = load_optional_host_stored_config(env)?;
    let screen = resolve_screen_threshold(args.screen_threshold, env, stored_config.as_ref())?;
    let _validated_survey = args.survey.resolve_options(env)?;
    let apprise = resolve_apprise_threshold(args.apprise_threshold, env, stored_config.as_ref())?;
    let _validated_batch_size =
        resolve_apprise_batch_size(args.apprise_batch_size, env, stored_config.as_ref())?;
    let _validated_concurrency =
        resolve_apprise_concurrency(args.apprise_concurrency, env, stored_config.as_ref())?;
    let _validated_retry = args
        .transport
        .resolve_retry_policy(env, stored_config.as_ref())?;
    let _validated_timeout = args
        .transport
        .resolve_explicit_timeout(env, stored_config.as_ref())?;
    Ok((stored_config, AppriseThresholds { screen, apprise }))
}

fn ensure_stage_prefixed_flags(args: &AdviseArgs) -> Result<(), CliError> {
    args.rejected_unqualified
        .validate(&crate::cli::node_args::UnqualifiedTuningHints {
            subcommand: "advise",
            threshold_hint: "`--apprise-threshold <FLOAT>` or `--screen-threshold <FLOAT>`",
            model_hint: "`--advise-model <PROVIDER:MODEL>`, `--apprise-model <PROVIDER:MODEL>`, or `--screen-model <PROVIDER:MODEL>`",
            batch_hint: Some("`--apprise-batch-size <COUNT>`"),
            concurrency_hint: "`--apprise-concurrency <COUNT>`",
        })?;
    let _ = args.models.resolve_node_models()?;

    for (flag, val, stage) in [
        (
            "--classify-threshold",
            &args.rejected_classify_threshold,
            "classify",
        ),
        (
            "--classify-concurrency",
            &args.rejected_classify_concurrency,
            "classify",
        ),
        (
            "--docket-threshold",
            &args.rejected_docket_threshold,
            "docket",
        ),
        (
            "--docket-batch-size",
            &args.rejected_docket_batch_size,
            "docket",
        ),
        (
            "--docket-concurrency",
            &args.rejected_docket_concurrency,
            "docket",
        ),
        ("--admit-threshold", &args.rejected_admit_threshold, "admit"),
        (
            "--admit-concurrency",
            &args.rejected_admit_concurrency,
            "admit",
        ),
        ("--vet-threshold", &args.rejected_vet_threshold, "vet"),
        ("--vet-concurrency", &args.rejected_vet_concurrency, "vet"),
        ("--audit-threshold", &args.rejected_audit_threshold, "audit"),
        (
            "--audit-concurrency",
            &args.rejected_audit_concurrency,
            "audit",
        ),
    ] {
        if val.is_some() {
            return Err(CliError::usage(format!(
                "Out-of-closure flag `{flag}` is not valid for `canon-clerk advise` (`{stage}` is pruned from the Advisory Track closure).\n  \
                 Hint: Pass `--advise-model`, `--apprise-*`, `--screen-*`, or `--survey-*` flags on `canon-clerk advise`."
            )));
        }
    }

    Ok(())
}

pub(super) fn can_fast_forward_completed_advisory(
    args: &AdviseArgs,
    intake_opts: &IntakeOptions,
    incoming: Option<&Caseload>,
) -> bool {
    incoming.is_some_and(|c| c.advisory.is_some())
        && !intake_opts.has_designated_source()
        && args.canons.is_empty()
        && !args.survey.has_explicit_overrides()
        && args.screen_threshold.is_none()
        && args.apprise_threshold.is_none()
        && args.apprise_batch_size.is_none()
        && args.apprise_concurrency.is_none()
        && !args.models.has_overrides()
        && !has_provider_overrides(&args.provider)
}

pub(super) fn invalidate_overridden_namespaces(args: &AdviseArgs, caseload: &mut Caseload) {
    let provider_overridden = has_provider_overrides(&args.provider);
    if args.screen_threshold.is_some() || args.models.screen_model.is_some() || provider_overridden
    {
        caseload.screening = None;
        caseload.apprisal = None;
    }
    if args.apprise_threshold.is_some()
        || args.apprise_batch_size.is_some()
        || args.apprise_concurrency.is_some()
        || args.models.apprise_model.is_some()
        || provider_overridden
    {
        caseload.apprisal = None;
    }
    caseload.advisory = None;
}

pub(super) fn required_closure_nodes(caseload: &Caseload) -> Vec<HeuristicNode> {
    let mut nodes = Vec::new();
    if caseload.screening.is_none() {
        nodes.push(HeuristicNode::Screen);
    }
    if caseload.apprisal.is_none() {
        nodes.push(HeuristicNode::Apprise);
    }
    nodes.push(HeuristicNode::Advise);
    nodes
}
