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

//! Advisory-track Filing Feeder adapters (`intake` and `discover` for `apprise` and `advise`).

use super::{CascadeDiscoverRequest, FilingIntakeResult, map_discover_error, map_intake_error};
use crate::caseload::{Caseload, IntakeScope};
use crate::cli::CliError;
use crate::cli::provenance::StageDisposition;
use crate::cli::scheduler::merge_metadata_onto_intake;
use crate::discover::{DiscoverOptions, execute_discover};
use crate::intake::{IntakeOptions, execute_intake};
use crate::telemetry::{PipelineStage, TelemetrySession};

/// Executes `intake` within an Advisory cascade (`apprise`, `advise`).
///
/// Fast-forwards with [`StageDisposition::PrePopulated`] whenever no CLI filing sources are
/// designated (`!intake_opts.has_designated_source()`) and an `incoming` caseload is supplied.
/// When filing sources are designated, preserves any existing `.intake.intent` whenever
/// `intake_opts.intent` is unset and invalidates downstream Advisory sections affected by the
/// update (`.apprisal`, `.advisory`, plus `.screening` when intent changes and `.discovery` /
/// `.validation` when targets change).
///
/// # Errors
/// Returns [`CliError`] (usage exit code `2`) if neither filing sources nor an incoming caseload
/// are supplied, or if `execute_intake` fails with a missing input source or malformed unified
/// diff.
pub(crate) fn resolve_advisory_intake(
    stage_name: &str,
    intake_opts: &IntakeOptions,
    incoming: Option<Caseload>,
    telemetry: &TelemetrySession<'_>,
) -> Result<FilingIntakeResult, CliError> {
    if !intake_opts.has_designated_source() {
        let existing = incoming.ok_or_else(|| {
            CliError::usage(format!(
                "Missing upstream caseload or filing inputs for `{stage_name}`.\n  \
                 Hint: Supply `--intent \"...\"`, `--github-issue [<NUMBER>]`, target paths (`src/...`), a diff (`--diff -`), or an upstream `--caseload <PATH|->` with `.intake` populated."
            ))
        })?;
        return Ok(FilingIntakeResult {
            caseload: existing,
            disposition: StageDisposition::PrePopulated,
            intake_changed: false,
        });
    }

    telemetry.run_stage(PipelineStage::Intake, |_scope| {
        execute_advisory_intake_body(intake_opts, incoming)
    })
}

fn execute_advisory_intake_body(
    intake_opts: &IntakeOptions,
    mut incoming: Option<Caseload>,
) -> Result<FilingIntakeResult, CliError> {
    let cli_has_targets = intake_opts.all_targets
        || intake_opts.patch_content.is_some()
        || intake_opts.target_paths.is_some();

    if !cli_has_targets
        && let Some(existing) = incoming.as_mut()
        && let Some(prev_intake) = existing.intake.take()
    {
        let intent_overridden = intake_opts
            .intent
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let merged = merge_metadata_onto_intake(prev_intake, intake_opts);
        if intent_overridden {
            existing.screening = None;
        }
        existing.apprisal = None;
        existing.advisory = None;
        existing.intake = Some(merged);
        return Ok(FilingIntakeResult {
            caseload: existing.clone(),
            disposition: StageDisposition::Executed,
            intake_changed: false,
        });
    }

    let mut effective_opts = intake_opts.clone();
    if effective_opts.intent.is_none() {
        effective_opts.intent = incoming
            .as_ref()
            .and_then(|c| c.intake.as_ref())
            .and_then(|i| i.intent.clone());
    }

    let mut updated = execute_intake(&effective_opts, incoming).map_err(map_intake_error)?;
    if cli_has_targets {
        updated.discovery = None;
        updated.validation = None;
        updated.apprisal = None;
        updated.advisory = None;
    }
    Ok(FilingIntakeResult {
        caseload: updated,
        disposition: StageDisposition::Executed,
        intake_changed: cli_has_targets,
    })
}

/// Executes `discover` within an Advisory cascade (`apprise`, `advise`).
///
/// Fast-forwards with [`StageDisposition::PrePopulated`] when `caseload.discovery` is already
/// populated, `!request.intake_changed`, and `request.canons.is_empty()`. Otherwise invalidates
/// `.discovery`, `.validation`, `.apprisal`, and `.advisory` and runs discovery, automatically
/// enabling `all_canons` when `.intake` is absent or carries no target scope
/// (`scope != IntakeScope::AllTargets`, empty `target_paths`, and empty `diffs`).
///
/// # Errors
/// Returns [`CliError`] with usage exit code `2` on missing inputs, invalid canon globs,
/// path-escape violations, or malformed policy files, and runtime exit code `1` on workspace I/O
/// errors.
pub(crate) fn resolve_advisory_discover(
    request: &CascadeDiscoverRequest<'_>,
    mut caseload: Caseload,
    telemetry: &TelemetrySession<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if caseload.discovery.is_some() && !request.intake_changed && request.canons.is_empty() {
        return Ok((caseload, StageDisposition::PrePopulated));
    }

    caseload.discovery = None;
    caseload.validation = None;
    caseload.apprisal = None;
    caseload.advisory = None;

    let intake_has_targets = caseload.intake.as_ref().is_some_and(|i| {
        i.scope == IntakeScope::AllTargets || !i.target_paths.is_empty() || !i.diffs.is_empty()
    });
    let discover_opts = DiscoverOptions {
        all_canons: request.canons.all_canons || !intake_has_targets,
        canon_patterns: request.canons.canon.clone(),
        include_standard_canons: request.canons.include_standard_canons(),
        include_workspace_canons: request.canons.include_workspace_canons(),
        inline_canons: request.inline_canons.clone(),
    };

    let updated = telemetry.run_stage(PipelineStage::Discover, |_scope| {
        execute_discover(&discover_opts, caseload, request.snapshot).map_err(map_discover_error)
    })?;
    Ok((updated, StageDisposition::Executed))
}
