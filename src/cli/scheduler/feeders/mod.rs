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

//! Domain-role feeder runners for the CLI scheduler:
//! - **Filing Feeder:** `intake` → `discover` → `validate`
//! - **Environment Feeder:** `configure` & live model provider construction
//! - **Survey Feeder:** `survey` (bounded repository-identity context collection)

mod advisory_filing;
mod environment;
mod survey;

pub(crate) use advisory_filing::{resolve_advisory_discover, resolve_advisory_intake};
pub(crate) use environment::{
    EnvironmentOptionsRequest, build_live_model_provider, load_optional_host_stored_config,
    resolve_closure_environment_options, resolve_environment_options, run_environment_configure,
    run_environment_configure_checked,
};
pub(crate) use survey::{CascadeSurveyRequest, SurveySource, resolve_cascade_survey};

use super::{has_filing_metadata_overrides, merge_metadata_onto_intake};
use crate::caseload::Caseload;
use crate::cli::CliError;
use crate::cli::args::{CanonSelectionArgs, FilingSourceArgs};
use crate::cli::provenance::StageDisposition;
use crate::discover::{
    DiscoverError, DiscoverOptions, WorkspaceSnapshot, execute_discover, execute_discover_on_disk,
};
use crate::intake::{IntakeError, IntakeOptions, execute_intake};
use crate::telemetry::{PipelineStage, TelemetrySession};
use crate::validate::{ValidateError, ValidateOptions, execute_validate, execute_validate_on_disk};
use std::collections::BTreeMap;
use std::io::Read;
use std::num::NonZeroU64;
use std::path::Path;

/// Outcome of resolving `intake` within a multi-stage cascade.
pub(crate) struct FilingIntakeResult {
    /// Updated [`Caseload`] with `.intake` populated and invalidated downstream fields cleared.
    pub(crate) caseload: Caseload,
    /// Terminal provenance disposition for the `intake` stage.
    pub(crate) disposition: StageDisposition,
    /// Whether target paths, diffs, or inspectable filing metadata changed (requiring re-discovery).
    pub(crate) intake_changed: bool,
}

/// Bundled parameters for [`resolve_cascade_discover`] and [`resolve_advisory_discover`].
pub(crate) struct CascadeDiscoverRequest<'a> {
    /// Canon selection flags (`--all-canons`, `--canon`, `--no-standard-canons`, etc.).
    pub(crate) canons: &'a CanonSelectionArgs,
    /// Inline canon definitions resolved from CLI arguments or stdin.
    pub(crate) inline_canons: &'a BTreeMap<String, String>,
    /// Materialized workspace snapshot used to evaluate triggers and `exists:` preconditions.
    pub(crate) snapshot: &'a WorkspaceSnapshot,
    /// Whether upstream `intake` changed targets or inspectable metadata.
    pub(crate) intake_changed: bool,
}

/// Maps a domain [`DiscoverError`] to a typed [`CliError`] preserving exit code conventions
/// (`1` IO/runtime, `2` usage).
pub(crate) fn map_discover_error(err: DiscoverError) -> CliError {
    match err {
        DiscoverError::MissingInputSource
        | DiscoverError::InvalidGlob(_)
        | DiscoverError::PathEscapesWorkspace { .. }
        | DiscoverError::InvalidPolicyFile { .. } => CliError::usage(err.to_string()),
        DiscoverError::Io { .. } => CliError::runtime(err.to_string()),
    }
}

/// Maps a domain [`IntakeError`] to a typed [`CliError`] (`2` usage).
pub(crate) fn map_intake_error(err: IntakeError) -> CliError {
    match err {
        IntakeError::MissingInputSource | IntakeError::MalformedDiff(_) => {
            CliError::usage(err.to_string())
        }
    }
}

/// Maps a domain [`ValidateError`] to a typed [`CliError`].
pub(crate) fn map_validate_error(err: ValidateError) -> CliError {
    match err {
        ValidateError::MissingDiscovery => CliError::usage(err.to_string()),
        ValidateError::Discover(d) => map_discover_error(d),
    }
}

fn execute_intake_step(
    intake_opts: &IntakeOptions,
    incoming: Option<Caseload>,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    telemetry.run_stage(PipelineStage::Intake, |_scope| {
        execute_intake(intake_opts, incoming).map_err(map_intake_error)
    })
}

/// Executes Filing Feeder `intake` with optional `--github-issue` and explicit environment map,
/// honoring fast-forward skip semantics if `.intake` is already present.
///
/// # Errors
/// Returns [`CliError`] (usage exit code `2`) if no filing source or incoming caseload is supplied,
/// GitHub issue ingestion fails, or unified diff parsing fails.
pub(crate) fn run_filing_intake_with_issue_and_env(
    filing: &FilingSourceArgs,
    github_issue: Option<Option<NonZeroU64>>,
    incoming: Option<Caseload>,
    stdin: &mut dyn Read,
    env: &BTreeMap<String, String>,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    let intake_opts = filing
        .resolve_intake_options_with_issue_and_env(github_issue, stdin, env)?
        .intake;

    if intake_opts.has_designated_source() {
        execute_intake_step(&intake_opts, incoming, telemetry)
    } else if let Some(existing) = incoming {
        Ok(existing)
    } else {
        Err(CliError::usage(IntakeError::MissingInputSource.to_string()))
    }
}

/// Executes Filing Feeder `intake` using an explicit environment map, honoring fast-forward skip
/// semantics if `.intake` is already present.
///
/// # Errors
/// Returns [`CliError`] (usage exit code `2`) if no filing source or incoming caseload is supplied
/// or unified diff parsing fails.
pub(crate) fn run_filing_intake_with_env(
    filing: &FilingSourceArgs,
    incoming: Option<Caseload>,
    stdin: &mut dyn Read,
    env: &BTreeMap<String, String>,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    run_filing_intake_with_issue_and_env(filing, None, incoming, stdin, env, telemetry)
}

/// Executes the Filing Feeder `[intake, discover]` closure on disk with fast-forward skipping.
///
/// # Errors
/// Returns [`CliError`] with usage exit code `2` on missing inputs, invalid globs, path escapes,
/// or malformed policy files, and runtime exit code `1` on workspace I/O failures.
pub(crate) fn run_filing_discover_on_disk(
    filing: &FilingSourceArgs,
    canons: &CanonSelectionArgs,
    incoming: Option<Caseload>,
    workspace_root: &Path,
    stdin: &mut dyn Read,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    let intake_opts = filing.resolve_intake_options(stdin)?;
    let inline_canons = canons.resolve_inline_canons(stdin)?;

    let caseload_after_intake = if intake_opts.has_designated_source() {
        execute_intake_step(&intake_opts, incoming, telemetry)?
    } else if let Some(existing) = incoming {
        existing
    } else if canons.all_canons {
        Caseload::new()
    } else {
        return Err(CliError::usage(
            DiscoverError::MissingInputSource.to_string(),
        ));
    };

    if caseload_after_intake.discovery.is_some() && canons.is_empty() {
        Ok(caseload_after_intake)
    } else {
        let discover_opts = DiscoverOptions {
            all_canons: canons.all_canons,
            canon_patterns: canons.canon.clone(),
            include_standard_canons: canons.include_standard_canons(),
            include_workspace_canons: canons.include_workspace_canons(),
            inline_canons,
        };
        telemetry.run_stage(PipelineStage::Discover, |_scope| {
            execute_discover_on_disk(&discover_opts, caseload_after_intake, workspace_root)
                .map_err(map_discover_error)
        })
    }
}

/// Executes the Filing Feeder `[intake, discover, validate]` closure on disk with fast-forward skipping.
///
/// # Errors
/// Returns [`CliError`] with usage exit code `2` on missing discovery/inputs, invalid globs, or
/// malformed policy files, and runtime exit code `1` on workspace I/O failures.
pub(crate) fn run_filing_validate_on_disk(
    filing: &FilingSourceArgs,
    canons: &CanonSelectionArgs,
    incoming: Option<Caseload>,
    workspace_root: &Path,
    stdin: &mut dyn Read,
    max_warnings: Option<usize>,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    let intake_opts = filing.resolve_intake_options(stdin)?;
    let inline_canons = canons.resolve_inline_canons(stdin)?;

    let caseload_after_intake = if intake_opts.has_designated_source() {
        execute_intake_step(&intake_opts, incoming, telemetry)?
    } else if let Some(existing) = incoming {
        existing
    } else if canons.all_canons || !canons.canon.is_empty() || canons.has_inline_canon() {
        Caseload::new()
    } else {
        return Err(CliError::usage(ValidateError::MissingDiscovery.to_string()));
    };

    let caseload_after_discover = if caseload_after_intake.discovery.is_some() && canons.is_empty()
    {
        caseload_after_intake
    } else {
        let discover_opts = DiscoverOptions {
            all_canons: canons.all_canons
                || (caseload_after_intake.intake.is_none()
                    && (!canons.canon.is_empty() || canons.has_inline_canon())),
            canon_patterns: canons.canon.clone(),
            include_standard_canons: canons.include_standard_canons(),
            include_workspace_canons: canons.include_workspace_canons(),
            inline_canons,
        };
        telemetry.run_stage(PipelineStage::Discover, |_scope| {
            execute_discover_on_disk(&discover_opts, caseload_after_intake, workspace_root)
                .map_err(map_discover_error)
        })?
    };

    if caseload_after_discover.validation.is_some() && canons.is_empty() && max_warnings.is_none() {
        Ok(caseload_after_discover)
    } else {
        let validate_opts = ValidateOptions { max_warnings };
        telemetry.run_stage(PipelineStage::Validate, |_scope| {
            execute_validate_on_disk(&validate_opts, caseload_after_discover, workspace_root)
                .map_err(map_validate_error)
        })
    }
}

/// Executes `intake` within a multi-stage Adjudication cascade, fast-forwarding if `.intake`
/// is pre-populated and invalidating downstream Adjudication sections whenever inputs change.
///
/// # Errors
/// Returns [`CliError`] (usage exit code `2`) if neither filing inputs nor an incoming caseload
/// are supplied, or if unified diff parsing fails.
pub(crate) fn resolve_cascade_intake(
    stage_name: &str,
    intake_opts: &IntakeOptions,
    incoming: Option<Caseload>,
    telemetry: &TelemetrySession<'_>,
) -> Result<FilingIntakeResult, CliError> {
    if !intake_opts.has_designated_source() {
        let mut existing = incoming.ok_or_else(|| {
            CliError::usage(format!(
                "Missing upstream caseload or filing inputs for `{stage_name}`.\n  \
                 Hint: Provide target paths (`src/...`), pipe a diff (`--diff -`), or pass an upstream `--caseload <PATH|->` with `.intake` populated."
            ))
        })?;
        if let Some(ws_state) = intake_opts.workspace_state
            && let Some(intake) = existing.intake.as_mut()
        {
            intake.workspace_state = ws_state;
        }
        return Ok(FilingIntakeResult {
            caseload: existing,
            disposition: StageDisposition::PrePopulated,
            intake_changed: false,
        });
    }

    telemetry.run_stage(PipelineStage::Intake, |_scope| {
        execute_cascade_intake_body(intake_opts, incoming)
    })
}

fn clear_adjudication_sections(caseload: &mut Caseload) {
    caseload.docket = None;
    caseload.evidence = None;
    caseload.dismissal = None;
    caseload.vetting = None;
    caseload.verdict = None;
}

fn execute_cascade_intake_body(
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
        let pr_meta_added = has_filing_metadata_overrides(intake_opts);
        let merged = merge_metadata_onto_intake(prev_intake, intake_opts);
        clear_adjudication_sections(existing);
        existing.intake = Some(merged);
        if pr_meta_added {
            existing.discovery = None;
            existing.validation = None;
        }
        return Ok(FilingIntakeResult {
            caseload: existing.clone(),
            disposition: StageDisposition::Executed,
            intake_changed: pr_meta_added,
        });
    }

    let mut updated = execute_intake(intake_opts, incoming).map_err(map_intake_error)?;
    updated.discovery = None;
    updated.validation = None;
    clear_adjudication_sections(&mut updated);
    Ok(FilingIntakeResult {
        caseload: updated,
        disposition: StageDisposition::Executed,
        intake_changed: true,
    })
}

/// Executes `discover` within an Adjudication cascade, fast-forwarding if `.discovery` is
/// pre-populated and neither `intake` nor canon selection flags changed.
///
/// # Errors
/// Returns [`CliError`] with usage exit code `2` on invalid canon globs, path-escape violations,
/// or malformed policy files, and runtime exit code `1` on workspace I/O errors.
pub(crate) fn resolve_cascade_discover(
    request: &CascadeDiscoverRequest<'_>,
    mut caseload: Caseload,
    telemetry: &TelemetrySession<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if caseload.discovery.is_some() && !request.intake_changed && request.canons.is_empty() {
        return Ok((caseload, StageDisposition::PrePopulated));
    }

    caseload.discovery = None;
    caseload.validation = None;
    clear_adjudication_sections(&mut caseload);

    let discover_opts = DiscoverOptions {
        all_canons: request.canons.all_canons,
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

/// Executes `validate` within a converged closure, fast-forwarding if `.validation` is already populated.
///
/// # Errors
/// Returns [`CliError`] with usage exit code `2` if `.discovery` is missing or policy/glob
/// validation fails, and runtime exit code `1` on workspace I/O errors.
pub(crate) fn resolve_closure_validate(
    caseload: Caseload,
    snapshot: &WorkspaceSnapshot,
    telemetry: &TelemetrySession<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if caseload.validation.is_some() {
        return Ok((caseload, StageDisposition::PrePopulated));
    }
    let updated = telemetry.run_stage(PipelineStage::Validate, |_scope| {
        execute_validate(&ValidateOptions::default(), caseload, snapshot)
            .map_err(map_validate_error)
    })?;
    Ok((updated, StageDisposition::Executed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::{RecordingTelemetrySink, SteppingTelemetryClock};
    use std::io::Cursor;

    mod error_mapping {
        use super::*;

        #[test]
        fn test_map_discover_error_exit_codes() {
            let missing = DiscoverError::MissingInputSource;
            assert_eq!(map_discover_error(missing).exit_code(), 2);

            let glob_err = DiscoverError::InvalidGlob(
                crate::discover::GlobPattern::parse("[unclosed").unwrap_err(),
            );
            assert_eq!(map_discover_error(glob_err).exit_code(), 2);

            let io_err = DiscoverError::Io {
                path: "foo".to_string(),
                message: "not found".to_string(),
            };
            assert_eq!(map_discover_error(io_err).exit_code(), 1);
        }
    }

    mod fast_forward_telemetry_omission {
        use super::*;

        #[test]
        fn test_filing_intake_fast_forward_skips_stage_events() {
            let sink = RecordingTelemetrySink::new();
            let clock = SteppingTelemetryClock::new(1_767_225_600_000, 5);
            let session = TelemetrySession::new(&sink, &clock);

            let existing = Caseload::new();
            let filing = FilingSourceArgs::default();
            let mut stdin = Cursor::new(b"");
            let result = run_filing_intake_with_issue_and_env(
                &filing,
                None,
                Some(existing.clone()),
                &mut stdin,
                &BTreeMap::new(),
                &session,
            )
            .expect("fast-forward skip on intake");
            assert_eq!(result, existing);
            assert!(sink.events().is_empty());
        }
    }
}
