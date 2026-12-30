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

use super::{has_filing_metadata_overrides, merge_metadata_onto_intake};
use crate::caseload::{Caseload, CaseloadConfig, HeuristicNode};
use crate::cli::CliError;
use crate::cli::args::{CanonSelectionArgs, FilingSourceArgs, ProviderConfigArgs};
use crate::cli::provenance::StageDisposition;
use crate::configure::{
    ConfigureError, ConfigureOptions, ConfigureScope, StoredConfig,
    can_fast_forward_existing_config, check_retired_env_vars, execute_configure,
    load_host_config_file, resolve_default_config_path, resolve_provider_connections,
};
use crate::discover::{
    DiscoverError, DiscoverOptions, WorkspaceSnapshot, execute_discover, execute_discover_on_disk,
};
use crate::intake::{IntakeError, IntakeOptions, execute_intake};
use crate::provider::{MultiModelProvider, RetryPolicy};
use crate::telemetry::{PipelineStage, TelemetrySession};
use crate::validate::{ValidateError, ValidateOptions, execute_validate, execute_validate_on_disk};
use std::collections::BTreeMap;
use std::env;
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

/// Bundled parameters for [`resolve_cascade_discover`].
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

/// Bundled parameters for [`resolve_closure_environment_options`].
pub(crate) struct EnvironmentOptionsRequest<'a> {
    /// Provider, credential, endpoint, and extended-thinking CLI flags.
    pub(crate) provider: &'a ProviderConfigArgs,
    /// Explicit per-node `<provider>:<model>` overrides resolved from subcommand args.
    pub(crate) node_models: BTreeMap<HeuristicNode, String>,
    /// Exact heuristic node scope required for this closure.
    pub(crate) scope: ConfigureScope,
    /// Optional pre-loaded host `config.json`.
    pub(crate) stored_config: Option<StoredConfig>,
    /// Explicit environment variable map (injected for hermetic testing).
    pub(crate) env: &'a BTreeMap<String, String>,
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

/// Loads and validates `~/.config/canon-clerk/config.json` when present in `env` (`XDG_CONFIG_HOME` / `HOME`).
pub(crate) fn load_optional_host_stored_config(
    env: &BTreeMap<String, String>,
) -> Result<Option<StoredConfig>, CliError> {
    let cwd = env::current_dir().ok();
    match resolve_default_config_path(env) {
        Some(cfg_path) => {
            let loaded = load_host_config_file(&cfg_path, cwd.as_deref())
                .map_err(|err| CliError::usage(err.to_string()))?;
            if let Some(ref stored) = loaded {
                stored
                    .validate_schema(Some(&cfg_path))
                    .map_err(|err| CliError::usage(err.to_string()))?;
            }
            Ok(loaded)
        }
        None => Ok(None),
    }
}

/// Resolves host config file, environment variables, and CLI overrides into Environment Feeder [`ConfigureOptions`].
pub(crate) fn resolve_environment_options(
    provider: &ProviderConfigArgs,
    node_models: BTreeMap<HeuristicNode, String>,
    env: &BTreeMap<String, String>,
) -> Result<ConfigureOptions, CliError> {
    let stored_config = load_optional_host_stored_config(env)?;
    resolve_closure_environment_options(EnvironmentOptionsRequest {
        provider,
        node_models,
        scope: ConfigureScope::AllProvisioned,
        stored_config,
        env,
    })
}

/// Resolves Environment Feeder [`ConfigureOptions`] for a specific [`ConfigureScope`] using an already-loaded [`StoredConfig`].
pub(crate) fn resolve_closure_environment_options(
    request: EnvironmentOptionsRequest<'_>,
) -> Result<ConfigureOptions, CliError> {
    let thinking_level = request.provider.validate_thinking_flags()?;
    check_retired_env_vars(request.env).map_err(|err| CliError::usage(err.to_string()))?;

    Ok(ConfigureOptions {
        provider: request.provider.provider.clone(),
        node_models: request.node_models,
        thinking_level,
        reasoning_budget: request.provider.reasoning_budget,
        gemini_api_key: request.provider.gemini_api_key.clone(),
        typesafe_api_key: request.provider.typesafe_api_key.clone(),
        local_api_key: request.provider.local_api_key.clone(),
        gemini_base_url: request.provider.gemini_base_url.clone(),
        typesafe_base_url: request.provider.typesafe_base_url.clone(),
        local_base_url: request.provider.local_base_url.clone(),
        scope: request.scope,
        env: request.env.clone(),
        stored_config: request.stored_config,
    })
}

/// Executes Environment Feeder `configure`, preserving [`ConfigureError`] so callers such as
/// `audit --on-missing-credentials skip` can distinguish missing API keys from other usage errors.
pub(crate) fn run_environment_configure_checked(
    options: &ConfigureOptions,
    incoming: Option<Caseload>,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, ConfigureError> {
    check_retired_env_vars(&options.env)?;
    if let Some(existing) = incoming.as_ref()
        && can_fast_forward_existing_config(options, existing.config.as_ref())
    {
        Ok(existing.clone())
    } else {
        telemetry.run_stage(PipelineStage::Configure, |_scope| {
            execute_configure(options, incoming)
        })
    }
}

/// Executes Environment Feeder `configure`, fast-forwarding if `.config` already satisfies
/// `options.scope` and no explicit CLI overrides are specified.
pub(crate) fn run_environment_configure(
    options: &ConfigureOptions,
    incoming: Option<Caseload>,
    telemetry: &TelemetrySession<'_>,
) -> Result<Caseload, CliError> {
    run_environment_configure_checked(options, incoming, telemetry)
        .map_err(|err| CliError::usage(err.to_string()))
}

/// Builds a live [`MultiModelProvider`] from the unified [`crate::configure::ProviderConnection`] map
/// resolved strictly for the executed nodes in `options.scope`.
pub(crate) fn build_live_model_provider(
    options: &ConfigureOptions,
    config: &CaseloadConfig,
    retry_policy: RetryPolicy,
) -> Result<MultiModelProvider, CliError> {
    let connections = resolve_provider_connections(options, config)
        .map_err(|err| CliError::usage(err.to_string()))?;
    Ok(MultiModelProvider::from_connections(
        connections,
        retry_policy,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caseload::CaseloadConfig;
    use crate::telemetry::{RecordingTelemetrySink, SteppingTelemetryClock, TelemetryEvent};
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

        #[test]
        fn test_environment_configure_fast_forward_vs_executed_events() {
            let sink = RecordingTelemetrySink::new();
            let clock = SteppingTelemetryClock::new(1_767_225_600_000, 5);
            let session = TelemetrySession::new(&sink, &clock);

            let existing = Caseload::new().with_config(
                CaseloadConfig::default()
                    .with_node_model(HeuristicNode::Docket, "google:gemini-2.5-flash-lite")
                    .with_node_model(HeuristicNode::Audit, "google:gemini-2.5-pro"),
            );
            let options = ConfigureOptions::default();
            let result = run_environment_configure(&options, Some(existing.clone()), &session)
                .expect("fast-forward skip on config");
            assert_eq!(result, existing);
            assert!(sink.events().is_empty());

            let executed_opts = ConfigureOptions {
                gemini_api_key: Some("test-key".to_string()),
                ..options
            };
            run_environment_configure(&executed_opts, None, &session)
                .expect("executed configure stage");
            assert_eq!(sink.events().len(), 2);
            assert!(matches!(
                sink.events()[0],
                TelemetryEvent::StageStart {
                    stage: PipelineStage::Configure,
                    ..
                }
            ));
            assert!(matches!(
                sink.events()[1],
                TelemetryEvent::StageFinish {
                    stage: PipelineStage::Configure,
                    usage: None,
                    ..
                }
            ));
        }
    }
}
