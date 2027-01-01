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

//! Environment Feeder runners (`configure` & live model provider construction).

use crate::caseload::{Caseload, CaseloadConfig, HeuristicNode};
use crate::cli::CliError;
use crate::cli::args::ProviderConfigArgs;
use crate::configure::{
    ConfigureError, ConfigureOptions, ConfigureScope, StoredConfig,
    can_fast_forward_existing_config, check_retired_env_vars, execute_configure,
    load_host_config_file, resolve_default_config_path, resolve_provider_connections,
};
use crate::provider::{MultiModelProvider, RetryPolicy};
use crate::telemetry::{PipelineStage, TelemetrySession};
use std::collections::BTreeMap;
use std::env;
use std::path::Path;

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

/// Loads and validates `~/.config/canon-clerk/config.json` resolved from `env`
/// (`XDG_CONFIG_HOME`, `HOME`, or `APPDATA`), enforcing workspace isolation against
/// `workspace_root` when provided.
///
/// When `workspace_root` is `None`, workspace-containment checks are skipped.
/// Returns `Ok(None)` when no config directory is resolvable from `env` or no host config file
/// exists at the resolved path.
///
/// # Errors
/// Returns [`CliError`] (usage exit code `2`) if the host config file lies inside `workspace_root`,
/// fails POSIX permission checks, cannot be read or parsed, or fails schema validation.
pub(crate) fn load_optional_host_stored_config(
    env: &BTreeMap<String, String>,
    workspace_root: Option<&Path>,
) -> Result<Option<StoredConfig>, CliError> {
    match resolve_default_config_path(env) {
        Some(cfg_path) => {
            let loaded = load_host_config_file(&cfg_path, workspace_root)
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
///
/// # Errors
/// Returns [`CliError`] (usage exit code `2`) if host config loading/validation fails, thinking flags are invalid, or retired environment variables are set.
pub(crate) fn resolve_environment_options(
    provider: &ProviderConfigArgs,
    node_models: BTreeMap<HeuristicNode, String>,
    env: &BTreeMap<String, String>,
) -> Result<ConfigureOptions, CliError> {
    let cwd = env::current_dir().ok();
    let stored_config = load_optional_host_stored_config(env, cwd.as_deref())?;
    resolve_closure_environment_options(EnvironmentOptionsRequest {
        provider,
        node_models,
        scope: ConfigureScope::AllProvisioned,
        stored_config,
        env,
    })
}

/// Resolves closure-scoped Environment Feeder [`ConfigureOptions`] using explicit env and stored-config seams.
///
/// # Errors
/// Returns [`CliError`] (usage exit code `2`) if thinking flags are invalid or retired environment variables are present in `request.env`.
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
///
/// # Errors
/// Returns [`ConfigureError`] if retired environment variables are set, provider/model bindings are invalid, or required credentials are missing.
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
///
/// # Errors
/// Returns [`CliError`] (usage exit code `2`) if configuration resolution or credential validation fails.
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
///
/// # Errors
/// Returns [`CliError`] (usage exit code `2`) if provider connection credentials or endpoints cannot be resolved for `options.scope`.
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
    use crate::telemetry::{RecordingTelemetrySink, SteppingTelemetryClock, TelemetryEvent};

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
        let env = BTreeMap::new();
        let options = resolve_closure_environment_options(EnvironmentOptionsRequest {
            provider: &ProviderConfigArgs::default(),
            node_models: BTreeMap::new(),
            scope: ConfigureScope::AllProvisioned,
            stored_config: None,
            env: &env,
        })
        .expect("resolve isolated environment options");
        let result = run_environment_configure(&options, Some(existing.clone()), &session)
            .expect("fast-forward skip on config");
        assert_eq!(result, existing);
        assert!(sink.events().is_empty());

        let executed_opts = ConfigureOptions {
            gemini_api_key: Some("test-key".to_string()),
            env: BTreeMap::new(),
            stored_config: None,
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
