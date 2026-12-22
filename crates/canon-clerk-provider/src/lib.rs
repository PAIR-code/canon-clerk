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

//! Provider transport, configuration resolution, probing, telemetry, and GitHub integration for Canon Clerk.

pub mod concurrency;
pub mod configure;
pub mod github;
pub mod probe;
pub mod provider;
pub mod telemetry;

pub(crate) use canon_clerk_core::caseload;

pub use configure::{
    AuthPolicy, ConfigureError, ConfigureOptions, ConfigureScope, DEFAULT_LOCAL_BASE_URL,
    ENV_ADMIT_MODEL, ENV_ADVISE_MODEL, ENV_APPRISE_MODEL, ENV_AUDIT_MODEL, ENV_DOCKET_MODEL,
    ENV_GEMINI_API_KEY, ENV_GEMINI_BASE_URL, ENV_LOCAL_API_KEY, ENV_LOCAL_BASE_URL, ENV_PROVIDER,
    ENV_REASONING_BUDGET, ENV_SCREEN_MODEL, ENV_THINKING_LEVEL, ENV_TYPESAFE_API_KEY,
    ENV_TYPESAFE_BASE_URL, ENV_VET_MODEL, ModelCapability, PROVIDER_CAPABILITIES, ProtocolDriver,
    ProviderAuth, ProviderCapability, ProviderConnection, ProviderProfile, ProviderRegistry,
    StoredConfig, StoredDefaultsConfig, StoredNodeConfig, StoredProviderConfig,
    can_fast_forward_existing_config, check_retired_env_vars, execute_configure,
    is_discriminative_model, load_host_config_file, model_capability, normalize_model_specifier,
    parse_thinking_level, provider_capability, resolve_default_config_path, resolve_gemini_api_key,
    resolve_provider_connections, verified_credential_labels,
};
pub use github::{
    CheckRunConclusion, CheckRunPublisher, CheckRunReport, DEFAULT_GITHUB_API_TIMEOUT,
    DEFAULT_GITHUB_API_URL, DEFAULT_GITHUB_CHECK_NAME, ENV_CANON_CLERK_GITHUB_CHECK_RUN_ID,
    ENV_GH_TOKEN, ENV_GITHUB_API_URL, ENV_GITHUB_EVENT_NAME, ENV_GITHUB_EVENT_PATH,
    ENV_GITHUB_REPOSITORY, ENV_GITHUB_SHA, ENV_GITHUB_TOKEN,
    GITHUB_CHECKS_MAX_ANNOTATIONS_PER_REQUEST, GITHUB_CHECKS_MAX_OUTPUT_CHARS, GithubCheckTarget,
    GithubChecksClient, GithubChecksError, GithubPullRequestEventContext, GithubPullRequestFetcher,
    GithubPullRequestMetadata, GithubPullRequestTarget, PublishedCheckRun,
    ResolvedGithubPullRequest, extract_pr_head_sha_from_event_json, is_pull_request_target_event,
    parse_pr_context_from_event_path, parse_pr_event_json, resolve_github_check_target,
    resolve_github_check_target_with_options, resolve_github_pr_filing,
};
pub use probe::{
    DEFAULT_PROBE_TIMEOUT, ENV_PROBE_TIMEOUT_MS, EndpointProber, GeminiDecisionsEndpointProber,
    GeminiEndpointProber, MultiProviderEndpointProber, ProbeError, ProbeOptions,
    TypesafeEndpointProber, execute_probe,
};
pub use provider::{
    DEFAULT_BASE_BACKOFF, DEFAULT_COOLDOWN_SLOT, DEFAULT_GEMINI_BASE_URL,
    DEFAULT_GENERATION_TIMEOUT, DEFAULT_LOCAL_GENERATION_TIMEOUT,
    DEFAULT_LOCAL_MAX_CONCURRENT_CALLS, DEFAULT_MAX_BACKOFF, DEFAULT_MAX_RETRIES,
    DEFAULT_TYPESAFE_BASE_URL, DecisionBudgetProfile, DecisionModelProvider, DecisionRequest,
    DecisionResponse, ENV_MAX_BACKOFF_MS, ENV_MAX_RETRIES, ENV_TIMEOUT_MS, GeminiDecisionProvider,
    GeminiModelProvider, GenerationRequest, GenerationResponse, MultiModelProvider, ProviderError,
    RetryNotification, RetryObserver, RetryPolicy, SharedHttpRequester, StructuredModelProvider,
    TokenUsage, TypesafeDecisionProvider, default_concurrency_for_model, default_timeout_for_model,
    is_decision_context_limit_error, partition_decision_items,
};
pub use telemetry::{
    CompositeTelemetrySink, InstrumentedModelProvider, JsonlWriterSink, NoopTelemetryClock,
    NoopTelemetrySink, PipelineStage, RecordingTelemetrySink, StageScope, SteppingTelemetryClock,
    SystemTelemetryClock, TelemetryClock, TelemetryEvent, TelemetrySession, TelemetrySink,
    format_unix_millis_iso8601,
};
