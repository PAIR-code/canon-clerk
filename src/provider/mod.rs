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

//! Provider-agnostic hexagonal structured-generation port and adapter exports (`docs/architecture/overview.md` §3).

pub mod decision;
pub(crate) mod gemini;
pub(crate) mod gemini_decisions;
mod gemini_wire;
mod requester;
mod retry;
mod retry_delay;
mod runtime;
mod typesafe;
mod typesafe_wire;

pub(crate) use runtime::{HttpAuth, build_pooled_http_client, http_reactor_handle};

pub use crate::caseload::{
    DEFAULT_AUDIT_THINKING_LEVEL, DEFAULT_PROBE_THINKING_LEVEL, ThinkingLevel,
};
pub(crate) use decision::partition_decision_items;
pub use decision::{
    DEFAULT_LOCAL_MAX_CONCURRENT_CALLS, DecisionBudgetProfile, DecisionModelProvider,
    DecisionRequest, DecisionResponse, MultiModelProvider, TypesafeDecisionProvider,
    default_concurrency_for_model,
};
pub use gemini::{DEFAULT_GEMINI_BASE_URL, GeminiModelProvider};
pub(crate) use gemini::{
    classify_gemini_http_error, extract_gemini_error_detail, strip_provider_prefix,
};
pub use gemini_decisions::GeminiDecisionProvider;
pub(crate) use gemini_decisions::{
    GeminiDecisionsRequest, GeminiDecisionsResponse, GeminiNoulQuestion,
    classify_gemini_decisions_http_error, is_decision_context_limit_error,
    post_gemini_decisions_json,
};
pub(crate) use gemini_wire::{GeminiThinkingConfig, build_probe_thinking_config};
pub use requester::{RetryObserver, SharedHttpRequester};
pub use retry::{
    DEFAULT_BASE_BACKOFF, DEFAULT_COOLDOWN_SLOT, DEFAULT_MAX_BACKOFF, DEFAULT_MAX_RETRIES,
    ENV_MAX_BACKOFF_MS, ENV_MAX_RETRIES, RetryNotification, RetryPolicy,
};
pub use typesafe::DEFAULT_TYPESAFE_BASE_URL;
pub(crate) use typesafe::post_typesafe_json;
pub(crate) use typesafe_wire::{
    TypesafeNoulQuestion, TypesafeSystemOneRequest, TypesafeSystemOneResponse,
    classify_typesafe_http_error, extract_typesafe_error_detail,
};

use crate::caseload::{
    DEFAULT_GOOGLE_DISCRIMINATOR_MODEL, DEFAULT_GOOGLE_GENERATOR_MODEL,
    DEFAULT_LOCAL_DISCRIMINATOR_MODEL, DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL, LOCAL_PROVIDER,
    TYPESAFE_PROVIDER,
};
use crate::configure::{MissingCredentialSpec, model_provider};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::Duration;

/// Default per-request timeout for cloud heuristic evaluation turns (`transport.md` §6).
pub const DEFAULT_GENERATION_TIMEOUT: Duration = Duration::from_secs(60);

/// Default per-request timeout for built-in `local:*` heuristic evaluation turns (`transport.md` §6).
pub const DEFAULT_LOCAL_GENERATION_TIMEOUT: Duration = Duration::from_secs(180);

/// Environment variable name for overriding the heuristic evaluation per-attempt wire timeout (`--timeout <MS>`).
pub const ENV_TIMEOUT_MS: &str = "CANON_CLERK_TIMEOUT_MS";

/// Resolves the profile-calibrated default per-attempt wire timeout (`180s` for built-in `local:*`, else `60s`).
pub fn default_timeout_for_model(model_specifier: &str) -> Duration {
    if model_provider(model_specifier) == LOCAL_PROVIDER {
        DEFAULT_LOCAL_GENERATION_TIMEOUT
    } else {
        DEFAULT_GENERATION_TIMEOUT
    }
}

/// Provider-neutral input specification for deterministic, schema-constrained model generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GenerationRequest {
    /// Canonical provider-prefixed model identifier (e.g. `"google:gemini-4-carbon"`).
    pub model_specifier: String,
    /// Authoritative system-level role and evaluation instructions.
    pub system_instruction: String,
    /// Stage-specific user prompt containing candidate canons and tendered or admitted exhibits.
    pub user_prompt: String,
    /// JSON Schema enforcing constrained structured output and reason-first property ordering.
    pub response_schema: serde_json::Value,
    /// Optional qualitative reasoning effort tier (`minimal`, `low`, `medium`, `high`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_level: Option<ThinkingLevel>,
    /// Optional maximum reasoning token budget for extended thinking (e.g. during `audit`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_budget: Option<u32>,
    /// Per-request timeout ceiling.
    pub timeout: Duration,
    /// Optional concise work-unit identifier (e.g. `canon_ref` or slice label) for per-call telemetry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call_label: Option<String>,
}

/// Token accounting telemetry returned by a model generation turn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    /// Input tokens consumed by system instructions, user prompt, and response schema.
    pub prompt_tokens: u64,
    /// Output tokens emitted in the structured JSON completion candidate.
    pub completion_tokens: u64,
    /// Reasoning/thinking tokens expended prior to emitting structured output.
    pub reasoning_tokens: u64,
    /// Cumulative tokens billed across prompt, reasoning, and completion phases.
    pub total_tokens: u64,
}

impl TokenUsage {
    /// Accumulates token counts from `other` into `self` using saturating addition.
    pub fn accumulate(&mut self, other: Self) {
        self.prompt_tokens = self.prompt_tokens.saturating_add(other.prompt_tokens);
        self.completion_tokens = self
            .completion_tokens
            .saturating_add(other.completion_tokens);
        self.reasoning_tokens = self.reasoning_tokens.saturating_add(other.reasoning_tokens);
        self.total_tokens = self.total_tokens.saturating_add(other.total_tokens);
    }
}

/// Normalized structured output and operational telemetry produced by [`StructuredModelProvider`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GenerationResponse {
    /// Decoded structured JSON object conforming to `request.response_schema`.
    pub payload: serde_json::Value,
    /// Concrete model version identifier reported by the upstream provider endpoint.
    pub resolved_model: String,
    /// End-to-end request roundtrip latency.
    pub latency: Duration,
    /// Token accounting metrics for out-of-band telemetry reporting.
    pub usage: TokenUsage,
    /// Extracted intermediate reasoning summary chunks when extended thinking is active.
    pub thoughts: Vec<String>,
}

/// Actionable errors emitted by [`StructuredModelProvider`] and [`DecisionModelProvider`] implementations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderError {
    /// Required provider API key is missing or blank.
    MissingProviderApiKey { slug: String },
    /// Model specifier targets a provider prefix not registered on the adapter.
    UnsupportedProvider {
        provider: String,
        model_specifier: String,
    },
    /// Model specifier is empty, contains whitespace, or omits the model identifier.
    InvalidModelSpecifier {
        model_specifier: String,
        reason: String,
    },
    /// Request `timeout` is zero (`0ms`).
    InvalidTimeout { timeout: Duration },
    /// Upstream HTTP request exceeded `timeout`.
    Timeout {
        model_specifier: String,
        timeout: Duration,
    },
    /// Network, DNS, TLS, or local async runtime failure before receiving an HTTP response.
    Transport {
        model_specifier: String,
        endpoint_host: Option<String>,
        message: String,
    },
    /// Upstream endpoint returned a non-2xx HTTP status (`401`/`403`, `404`, `429`, `5xx`, etc.).
    HttpStatus {
        status_code: u16,
        model_specifier: String,
        detail: String,
        diagnostic: String,
    },
    /// Upstream model blocked the prompt or candidate (safety filter, recitation, empty candidates, or token exhaustion).
    BlockedResponse {
        model_specifier: String,
        reason: String,
    },
    /// Upstream HTTP 2xx payload could not be parsed as a valid provider response envelope or lacked output content.
    MalformedResponse {
        model_specifier: String,
        reason: String,
    },
    /// Model text output could not be decoded into a structured JSON object matching schema expectations.
    SchemaDecode {
        model_specifier: String,
        message: String,
    },
}

impl ProviderError {
    /// Constructs a table-driven [`Self::MissingProviderApiKey`] error for `slug`.
    pub fn missing_api_key_for_slug(slug: &str) -> Self {
        Self::MissingProviderApiKey {
            slug: slug.to_string(),
        }
    }
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingProviderApiKey { slug } => f.write_str(
                &MissingCredentialSpec::for_slug(slug).format_diagnostic(Some("model evaluation")),
            ),
            Self::UnsupportedProvider {
                provider,
                model_specifier,
            } => write!(
                f,
                "Unsupported model provider `{provider}` in specifier `{model_specifier}`.\n  \
                 Hint: Built-in providers are `google` (`{DEFAULT_GOOGLE_DISCRIMINATOR_MODEL}`, `{DEFAULT_GOOGLE_GENERATOR_MODEL}`) \
                 and `typesafe` (`{DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL}`), or `local` (`{DEFAULT_LOCAL_DISCRIMINATOR_MODEL}`), or declare `providers.{provider}` in `~/.config/canon-clerk/config.json`."
            ),
            Self::InvalidModelSpecifier {
                model_specifier,
                reason,
            } => write!(
                f,
                "Invalid model specifier `{model_specifier}`: {reason}\n  \
                 Hint: Specify a canonical `<provider>:<model>` identifier such as `{DEFAULT_GOOGLE_DISCRIMINATOR_MODEL}`, \
                 `{DEFAULT_GOOGLE_GENERATOR_MODEL}`, `{DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL}`, or `{DEFAULT_LOCAL_DISCRIMINATOR_MODEL}`."
            ),
            Self::InvalidTimeout { timeout } => write!(
                f,
                "Invalid generation timeout `{}ms`: timeout must be greater than 0ms.\n  \
                 Hint: Configure a positive millisecond timeout via `--timeout <MS>` or `{ENV_TIMEOUT_MS}` (default: `{}` cloud, `{}` local).",
                timeout.as_millis(),
                DEFAULT_GENERATION_TIMEOUT.as_millis(),
                DEFAULT_LOCAL_GENERATION_TIMEOUT.as_millis(),
            ),
            Self::Timeout {
                model_specifier,
                timeout,
            } => write!(
                f,
                "Request to `{model_specifier}` timed out after {}ms.\n  \
                 Hint: Check network connectivity or increase `--timeout <MS>` (env: `{ENV_TIMEOUT_MS}`).",
                timeout.as_millis(),
            ),
            Self::Transport {
                model_specifier,
                endpoint_host,
                message,
            } => {
                let host = endpoint_host.as_deref().unwrap_or_else(|| {
                    match model_provider(model_specifier) {
                        TYPESAFE_PROVIDER => "api.typesafe.ai",
                        LOCAL_PROVIDER => "127.0.0.1:8080",
                        _ => "generativelanguage.googleapis.com",
                    }
                });
                write!(
                    f,
                    "Network connection failed for `{model_specifier}`: {message}\n  \
                     Hint: Verify connectivity and DNS/TLS access to `{host}`."
                )
            }
            Self::HttpStatus { diagnostic, .. } => f.write_str(diagnostic),
            Self::BlockedResponse {
                model_specifier,
                reason,
            } => write!(
                f,
                "Model response from `{model_specifier}` was blocked or empty: {reason}.\n  \
                 Hint: Inspect prompt inputs for policy triggers or increase `--reasoning-budget` if tokens were exhausted."
            ),
            Self::MalformedResponse {
                model_specifier,
                reason,
            } => write!(
                f,
                "Malformed response envelope from `{model_specifier}`: {reason}.\n  \
                 Hint: Retry the command or verify that `{model_specifier}` supports structured JSON generation."
            ),
            Self::SchemaDecode {
                model_specifier,
                message,
            } => write!(
                f,
                "Failed to decode structured JSON output from `{model_specifier}`: {message}.\n  \
                 Hint: Ensure `{model_specifier}` supports `responseSchema` constrained decoding and retry."
            ),
        }
    }
}

impl std::error::Error for ProviderError {}

/// Hexagonal outbound port for deterministic, schema-constrained structured LLM generation
/// (with optional discriminative `Noul` batch support for decision-model tiers).
pub trait StructuredModelProvider: Send + Sync {
    /// Executes a single structured generation turn and returns the decoded JSON object payload
    /// alongside token accounting and extracted reasoning thoughts.
    fn generate_structured(
        &self,
        request: &GenerationRequest,
    ) -> Result<GenerationResponse, ProviderError>;

    /// Executes a single structured generation turn while streaming real-time retry/cooldown notifications.
    fn generate_structured_observed(
        &self,
        request: &GenerationRequest,
        _on_retry: Option<RetryObserver<'_>>,
    ) -> Result<GenerationResponse, ProviderError> {
        self.generate_structured(request)
    }

    /// Evaluates batched binary `Noul` questions against a shared `state` when backed by a
    /// discriminative decision model (such as `google:gemini-decision-*` or `typesafe:jev-*`).
    fn evaluate_decisions(
        &self,
        request: &DecisionRequest,
    ) -> Result<DecisionResponse, ProviderError> {
        let provider = crate::configure::model_provider(&request.model_specifier).to_string();
        Err(ProviderError::UnsupportedProvider {
            provider,
            model_specifier: request.model_specifier.clone(),
        })
    }

    /// Evaluates batched binary `Noul` questions while streaming real-time retry/cooldown notifications.
    fn evaluate_decisions_observed(
        &self,
        request: &DecisionRequest,
        _on_retry: Option<RetryObserver<'_>>,
    ) -> Result<DecisionResponse, ProviderError> {
        self.evaluate_decisions(request)
    }

    /// Reports completion of an incremental stage work unit (`completed` of `total`) when
    /// observed by an active telemetry decorator.
    fn record_progress(&self, _completed: usize, _total: usize, _label: &str) {}

    /// Resets cooperative stage-abort state prior to or following a bounded concurrent stage run.
    fn clear_abort(&self) {}

    /// Signals cooperative stage abort so cooldown- or backoff-parked tasks wake immediately.
    fn notify_abort(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    mod port_contracts_and_error_formatting {
        use super::*;

        struct StubStructuredProvider {
            canned: GenerationResponse,
        }

        impl StructuredModelProvider for StubStructuredProvider {
            fn generate_structured(
                &self,
                _request: &GenerationRequest,
            ) -> Result<GenerationResponse, ProviderError> {
                Ok(self.canned.clone())
            }
        }

        #[test]
        fn test_hexagonal_port_round_trips_structured_request_and_response() {
            let provider: Box<dyn StructuredModelProvider> = Box::new(StubStructuredProvider {
                canned: GenerationResponse {
                    payload: json!({
                        "apprisal_summary": "Governs cache expiration rules.",
                        "apprisal_score": 0.91
                    }),
                    resolved_model: "gemini-2.5-flash-lite".to_string(),
                    latency: Duration::from_millis(142),
                    usage: TokenUsage {
                        prompt_tokens: 310,
                        completion_tokens: 45,
                        reasoning_tokens: 0,
                        total_tokens: 355,
                    },
                    thoughts: Vec::new(),
                },
            });

            let request = GenerationRequest {
                model_specifier: DEFAULT_GOOGLE_DISCRIMINATOR_MODEL.to_string(),
                system_instruction: "Evaluate statutory jurisdiction.".to_string(),
                user_prompt: "Intent: add auth cache".to_string(),
                response_schema: json!({"type": "object"}),
                thinking_level: None,
                reasoning_budget: None,
                timeout: DEFAULT_GENERATION_TIMEOUT,
                call_label: None,
            };

            let encoded_req = serde_json::to_string(&request).expect("serialize request");
            assert!(!encoded_req.contains("reasoning_budget"));
            let decoded_req: GenerationRequest =
                serde_json::from_str(&encoded_req).expect("deserialize request");
            assert_eq!(decoded_req, request);

            let response = provider
                .generate_structured(&request)
                .expect("stub generation must succeed");
            assert_eq!(response.payload["apprisal_score"], json!(0.91));
            assert_eq!(response.usage.total_tokens, 355);
        }

        #[test]
        fn test_all_provider_error_variants_include_actionable_remediation_hints() {
            let errors = [
                ProviderError::missing_api_key_for_slug("google"),
                ProviderError::missing_api_key_for_slug("typesafe"),
                ProviderError::missing_api_key_for_slug("google-corp"),
                ProviderError::UnsupportedProvider {
                    provider: "openai".to_string(),
                    model_specifier: "openai:gpt-4o".to_string(),
                },
                ProviderError::InvalidModelSpecifier {
                    model_specifier: "google:".to_string(),
                    reason: "missing model id".to_string(),
                },
                ProviderError::InvalidTimeout {
                    timeout: Duration::ZERO,
                },
                ProviderError::Timeout {
                    model_specifier: DEFAULT_GOOGLE_DISCRIMINATOR_MODEL.to_string(),
                    timeout: Duration::from_secs(5),
                },
                ProviderError::Transport {
                    model_specifier: DEFAULT_GOOGLE_DISCRIMINATOR_MODEL.to_string(),
                    endpoint_host: None,
                    message: "connection refused".to_string(),
                },
                ProviderError::Transport {
                    model_specifier: "local-dev:kev-0.8b".to_string(),
                    endpoint_host: Some("127.0.0.1:8080".to_string()),
                    message: "connection refused".to_string(),
                },
                ProviderError::HttpStatus {
                    status_code: 429,
                    model_specifier: DEFAULT_GOOGLE_GENERATOR_MODEL.to_string(),
                    detail: "quota exceeded".to_string(),
                    diagnostic: classify_gemini_http_error(
                        429,
                        DEFAULT_GOOGLE_GENERATOR_MODEL,
                        "quota exceeded",
                    ),
                },
                ProviderError::BlockedResponse {
                    model_specifier: DEFAULT_GOOGLE_GENERATOR_MODEL.to_string(),
                    reason: "SAFETY".to_string(),
                },
                ProviderError::MalformedResponse {
                    model_specifier: DEFAULT_GOOGLE_DISCRIMINATOR_MODEL.to_string(),
                    reason: "invalid envelope".to_string(),
                },
                ProviderError::SchemaDecode {
                    model_specifier: DEFAULT_GOOGLE_DISCRIMINATOR_MODEL.to_string(),
                    message: "expected JSON object".to_string(),
                },
            ];

            for err in errors {
                let rendered = err.to_string();
                assert!(
                    rendered.contains("Hint:"),
                    "ProviderError display must provide an actionable Hint: {rendered}"
                );
            }
        }
    }
}
