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

//! Retry policy, quota guardrails, and failure classification (`docs/architecture/transport.md` §4).

use super::retry_delay::extract_advised_retry_delay;
use crate::provider::ProviderError;
use std::time::Duration;

/// Default maximum retry attempts per heuristic provider call (`2` retries = up to `3` total attempts).
pub const DEFAULT_MAX_RETRIES: u32 = 2;

/// Default maximum per-wait backoff duration (`90s` for rolling 60s TPM windows).
pub const DEFAULT_MAX_BACKOFF: Duration = Duration::from_secs(90);

/// Environment variable name for overriding `--max-retries`.
pub const ENV_MAX_RETRIES: &str = "CANON_CLERK_MAX_RETRIES";

/// Environment variable name for overriding `--max-backoff-ms`.
pub const ENV_MAX_BACKOFF_MS: &str = "CANON_CLERK_MAX_BACKOFF_MS";

/// Default initial backoff duration when no upstream retry delay is advised (`1s`).
pub const DEFAULT_BASE_BACKOFF: Duration = Duration::from_secs(1);

/// Default staggered slot spacing when releasing multiple cooldown-parked workers (`150ms`).
pub const DEFAULT_COOLDOWN_SLOT: Duration = Duration::from_millis(150);

/// Bounded retry and rate-limit cooldown policy applied by [`super::SharedHttpRequester`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Maximum retry attempts after Attempt 1 (`0` disables retries).
    pub max_retries: u32,
    /// Maximum permitted wait duration per cooldown or backoff sleep.
    pub max_backoff: Duration,
    /// Base delay for jittered exponential backoff (`1s` -> `3s`).
    pub base_backoff: Duration,
    /// Staggered release slot spacing across concurrent cooldown-parked workers.
    pub slot_spacing: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: DEFAULT_MAX_RETRIES,
            max_backoff: DEFAULT_MAX_BACKOFF,
            base_backoff: DEFAULT_BASE_BACKOFF,
            slot_spacing: DEFAULT_COOLDOWN_SLOT,
        }
    }
}

impl RetryPolicy {
    /// Constructs a [`RetryPolicy`] with explicit `max_retries` and `max_backoff` bounds.
    pub const fn new(max_retries: u32, max_backoff: Duration) -> Self {
        Self {
            max_retries,
            max_backoff,
            base_backoff: DEFAULT_BASE_BACKOFF,
            slot_spacing: DEFAULT_COOLDOWN_SLOT,
        }
    }

    /// Overrides base exponential backoff and staggered cooldown slot spacing (useful for sub-second loopback tests).
    pub const fn with_base_and_slot(
        mut self,
        base_backoff: Duration,
        slot_spacing: Duration,
    ) -> Self {
        self.base_backoff = base_backoff;
        self.slot_spacing = slot_spacing;
        self
    }

    pub(crate) fn effective_slot_spacing(&self) -> Duration {
        if self.max_backoff.is_zero() {
            Duration::ZERO
        } else {
            let cap = (self.max_backoff / 4).max(Duration::from_millis(1));
            self.slot_spacing.min(cap)
        }
    }
}

/// Out-of-band operational notice emitted immediately prior to sleeping on an origin cooldown or retry backoff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetryNotification {
    /// Optional concise work-unit identifier (e.g., `canon_path` or batch/slice label).
    pub label: Option<String>,
    /// Normalized target origin host (`generativelanguage.googleapis.com` or `127.0.0.1:<port>`).
    pub host: String,
    /// Retry attempt index (`0` for pre-dispatch origin cooldown waits before Attempt 1; `1..=max_retries` for retries).
    pub attempt: u32,
    /// Configured maximum retries per call.
    pub max_retries: u32,
    /// Planned wait duration.
    pub wait: Duration,
    /// Concise human-readable reason for the wait.
    pub reason: String,
}

/// Disposition computed for a non-2xx HTTP response under an active [`RetryPolicy`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HttpRetryDisposition {
    /// Response is transient; sleep `wait` (and optionally coalesce origin cooldown) before retrying.
    Retry {
        wait: Duration,
        update_origin_cooldown: bool,
        reason: String,
    },
    /// Response is non-recoverable or retries are exhausted; fail immediately with zero sleep.
    FailFast { diagnostic_suffix: Option<String> },
}

/// Extracts `(origin_bucket_key, display_host)` from a request URL (`scheme://host[:port]`).
pub(crate) fn extract_origin_key_and_host(url: &str) -> (String, String) {
    if let Ok(parsed) = reqwest::Url::parse(url)
        && let Some(host) = parsed.host_str()
    {
        let host_lower = host.to_ascii_lowercase();
        let display_host = match parsed.port() {
            Some(port) => format!("{host_lower}:{port}"),
            None => host_lower,
        };
        let origin_key = format!("{}://{display_host}", parsed.scheme());
        return (origin_key, display_host);
    }
    (url.to_string(), url.to_string())
}

/// Computes bounded jittered exponential backoff (`base * 3^(attempt - 1) + jitter`) capped at `policy.max_backoff`.
pub(crate) fn compute_exponential_backoff(
    policy: &RetryPolicy,
    retry_attempt: u32,
    jitter_seed: u64,
) -> Duration {
    if policy.max_backoff.is_zero() {
        return Duration::ZERO;
    }
    let exp = 3_u32.saturating_pow(retry_attempt.saturating_sub(1));
    let base = policy.base_backoff.saturating_mul(exp);
    let jitter = if policy.base_backoff.is_zero() {
        Duration::ZERO
    } else {
        let span_ms =
            (u64::try_from(policy.base_backoff.as_millis()).unwrap_or(u64::MAX) / 4).max(1);
        Duration::from_millis(jitter_seed % (span_ms + 1))
    };
    base.saturating_add(jitter).min(policy.max_backoff)
}

/// Returns `true` when an upstream `429` payload signals non-recoverable hard/daily/billing quota exhaustion.
fn is_hard_quota_exhausted(body: &str) -> bool {
    let compact: String = body
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    let lower = body.to_ascii_lowercase();

    if contains_zero_limit_token(&lower) {
        return true;
    }
    if compact.contains("\"quotalimitvalue\":\"0\"")
        || compact.contains("\"quota_limit_value\":\"0\"")
    {
        return true;
    }

    const HARD_QUOTA_MARKERS: [&str; 10] = [
        "perday",
        "per_day",
        "per day",
        "requestsperday",
        "tokensperday",
        "daily quota",
        "daily limit",
        "insufficient_quota",
        "billing hard limit",
        "plan and billing",
    ];
    HARD_QUOTA_MARKERS.iter().any(|m| lower.contains(m))
}

fn contains_zero_limit_token(lower: &str) -> bool {
    let needle = "limit: 0";
    let mut rest = lower;
    while let Some(pos) = rest.find(needle) {
        let after = &rest[pos + needle.len()..];
        let next_ch = after.chars().next();
        if !next_ch.is_some_and(|c| c.is_ascii_digit() || c == '.') {
            return true;
        }
        rest = after;
    }
    false
}

/// Upstream non-2xx HTTP response context evaluated against [`RetryPolicy`].
pub(crate) struct HttpErrorSample<'a> {
    pub(crate) status_code: u16,
    pub(crate) retry_after_header: Option<&'a str>,
    pub(crate) body: &'a str,
    pub(crate) completed_attempts: u32,
    pub(crate) now_unix_ms: u64,
    pub(crate) jitter_seed: u64,
}

/// Classifies an HTTP error status and payload into retry vs. fast-fail under `policy`.
pub(crate) fn classify_http_retry_disposition(
    sample: &HttpErrorSample<'_>,
    policy: &RetryPolicy,
) -> HttpRetryDisposition {
    let status_code = sample.status_code;
    if status_code == 429 && is_hard_quota_exhausted(sample.body) {
        return HttpRetryDisposition::FailFast {
            diagnostic_suffix: Some(
                "Non-recoverable daily or `limit: 0` billing quota exhausted; automatic retry skipped. \
                 Hint: Upgrade your provider quota/billing tier or switch models via `--provider` / `--<node>-model`."
                    .to_string(),
            ),
        };
    }

    let is_retryable_status = matches!(status_code, 429 | 500 | 502 | 503 | 504);
    if !is_retryable_status {
        return HttpRetryDisposition::FailFast {
            diagnostic_suffix: None,
        };
    }

    let advised =
        extract_advised_retry_delay(sample.retry_after_header, sample.body, sample.now_unix_ms);
    if let Some(delay) = advised
        && delay > policy.max_backoff
    {
        return HttpRetryDisposition::FailFast {
            diagnostic_suffix: Some(format!(
                "Upstream advised retry wait ({:.1}s) exceeds `--max-backoff-ms {}` ({:.1}s); failing fast without sleeping. \
                 Hint: Wait for the quota window to reset, pass a higher `--max-backoff-ms <MS>` (env: `{ENV_MAX_BACKOFF_MS}`), or upgrade your quota tier.",
                delay.as_secs_f64(),
                policy.max_backoff.as_millis(),
                policy.max_backoff.as_secs_f64(),
            )),
        };
    }

    if sample.completed_attempts > policy.max_retries
        || (status_code == 429 && policy.max_backoff.is_zero())
    {
        return HttpRetryDisposition::FailFast {
            diagnostic_suffix: None,
        };
    }

    let wait = advised.unwrap_or_else(|| {
        compute_exponential_backoff(policy, sample.completed_attempts, sample.jitter_seed)
    });
    let update_origin_cooldown = status_code == 429 || (status_code == 503 && advised.is_some());
    let reason = if status_code == 429 {
        "HTTP 429 rate limit".to_string()
    } else {
        format!("HTTP {status_code} upstream server error")
    };

    HttpRetryDisposition::Retry {
        wait,
        update_origin_cooldown,
        reason,
    }
}

/// Returns `Some(reason)` when a [`ProviderError`] from a failed wire attempt is transient and retryable.
pub(crate) fn classify_transport_retry_reason(err: &ProviderError) -> Option<String> {
    match err {
        ProviderError::Timeout { timeout, .. } => {
            Some(format!("wire timeout ({}ms)", timeout.as_millis()))
        }
        ProviderError::Transport { message, .. } => {
            let lower = message.to_ascii_lowercase();
            let non_retryable = [
                "failed to serialize json",
                "failed to initialize persistent async http runtime",
                "stage aborted",
                "connection refused",
                "certificate",
                "builder error",
            ];
            if non_retryable.iter().any(|m| lower.contains(m)) {
                None
            } else {
                Some("transient network/transport error".to_string())
            }
        }
        _ => None,
    }
}

/// Appends `suffix` to a [`ProviderError::HttpStatus`] diagnostic when fast-failing on quota/backoff bounds.
pub(crate) fn enrich_http_status_error(
    mut err: ProviderError,
    suffix: Option<&str>,
) -> ProviderError {
    if let (ProviderError::HttpStatus { diagnostic, .. }, Some(extra)) = (&mut err, suffix) {
        diagnostic.push(' ');
        diagnostic.push_str(extra);
    }
    err
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    mod multi_source_delay_parsing {
        use super::*;
        use crate::provider::{
            GeminiModelProvider, GenerationRequest, SharedHttpRequester, StructuredModelProvider,
        };
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::thread;

        fn probe_advised_429_fast_fail_diagnostic(
            retry_after_header: Option<&str>,
            body: &str,
        ) -> String {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
            let addr = listener.local_addr().expect("local addr");
            let hdr_owned = retry_after_header.map(ToOwned::to_owned);
            let body_owned = body.to_string();
            let server = thread::spawn(move || {
                let (mut stream, _) = listener.accept().expect("accept");
                let mut buf = [0_u8; 4096];
                let _ = stream.read(&mut buf);
                let mut resp = String::from(
                    "HTTP/1.1 429 Too Many Requests\r\nContent-Type: application/json\r\n",
                );
                if let Some(h) = hdr_owned {
                    resp.push_str(&format!("Retry-After: {h}\r\n"));
                }
                resp.push_str(&format!(
                    "Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body_owned.len(),
                    body_owned
                ));
                stream.write_all(resp.as_bytes()).expect("write 429");
            });

            // 10ms cap ensures any parsed wait > 10ms fails fast with zero sleep and reports the parsed wait.
            let provider = GeminiModelProvider::with_requester_and_base_url(
                "synthetic-key",
                SharedHttpRequester::new(RetryPolicy::new(1, Duration::from_millis(10))),
                format!("http://{addr}/v1beta"),
            );
            let req = GenerationRequest {
                model_specifier: "google:gemini-4-carbon".to_string(),
                system_instruction: String::new(),
                user_prompt: "ping".to_string(),
                response_schema: json!({"type": "object"}),
                thinking_level: None,
                reasoning_budget: None,
                timeout: Duration::from_secs(2),
                call_label: None,
            };
            let err = provider
                .generate_structured(&req)
                .expect_err("over-cap 429 must fail fast");
            server.join().expect("server joined");
            err.to_string()
        }

        #[test]
        fn test_precedence_retry_after_header_seconds_and_http_date() {
            // Header overrides conflicting body RetryInfo.
            let body = json!({
                "error": {
                    "message": "Please retry in 12s.",
                    "details": [{
                        "@type": "type.googleapis.com/google.rpc.RetryInfo",
                        "retryDelay": "25s"
                    }]
                }
            })
            .to_string();

            assert!(
                probe_advised_429_fast_fail_diagnostic(Some("42"), &body)
                    .contains("advised retry wait (42.0s)")
            );
            assert!(
                probe_advised_429_fast_fail_diagnostic(Some("0.08"), &body)
                    .contains("advised retry wait (0.1s)")
            );

            // Past HTTP-date clamps to 0ms (<= 10ms cap) and retries immediately without sleeping.
            use std::sync::Arc;
            use std::sync::atomic::{AtomicBool, Ordering};
            use std::time::Instant;

            let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
            listener
                .set_nonblocking(true)
                .expect("set nonblocking accept");
            let addr = listener.local_addr().expect("local addr");
            let shutdown = Arc::new(AtomicBool::new(false));
            let server_shutdown = Arc::clone(&shutdown);
            let server = thread::spawn(move || {
                let deadline = Instant::now() + Duration::from_secs(5);
                let mut attempts = 0_u32;
                while !server_shutdown.load(Ordering::Acquire) && Instant::now() < deadline {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                            let mut buf = [0_u8; 4096];
                            let _ = stream.read(&mut buf);
                            attempts += 1;
                            if attempts == 1 {
                                let resp = "HTTP/1.1 429 Too Many Requests\r\nRetry-After: Sun, 06 Nov 1994 08:49:37 GMT\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
                                let _ = stream.write_all(resp.as_bytes());
                            } else {
                                let ok = r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"{\"ok\":true}"}]},"finishReason":"STOP"}],"modelVersion":"gemini-4-carbon"}"#;
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    ok.len(),
                                    ok
                                );
                                let _ = stream.write_all(resp.as_bytes());
                                break;
                            }
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            });
            let provider = GeminiModelProvider::with_requester_and_base_url(
                "synthetic-key",
                SharedHttpRequester::new(RetryPolicy::new(1, Duration::from_millis(10))),
                format!("http://{addr}/v1beta"),
            );
            let req = GenerationRequest {
                model_specifier: "google:gemini-4-carbon".to_string(),
                system_instruction: String::new(),
                user_prompt: "ping".to_string(),
                response_schema: json!({"type": "object"}),
                thinking_level: None,
                reasoning_budget: None,
                timeout: Duration::from_secs(2),
                call_label: None,
            };
            let result = provider.generate_structured(&req);
            shutdown.store(true, Ordering::Release);
            server.join().expect("server joined");
            let resp = result.expect("past HTTP-date must clamp to 0ms and retry immediately");
            assert_eq!(resp.payload, json!({"ok": true}));
        }

        #[test]
        fn test_structured_google_retry_info_and_message_fallbacks() {
            let retry_info_body = json!({
                "error": {
                    "code": 429,
                    "message": "Resource has been exhausted. Please retry in 10s.",
                    "details": [{
                        "@type": "type.googleapis.com/google.rpc.RetryInfo",
                        "retryDelay": "56.125s"
                    }]
                }
            })
            .to_string();
            assert!(
                probe_advised_429_fast_fail_diagnostic(None, &retry_info_body)
                    .contains("advised retry wait (56.1s)")
            );

            let msg_only_body = json!({
                "error": {
                    "message": "Rate limit exceeded for model gemini-decision-1 (limit: 1000000 input tokens per minute on Tier 1). Please retry in 56s or upgrade your tier at https://ai.dev/rate-limit."
                }
            })
            .to_string();
            assert!(
                probe_advised_429_fast_fail_diagnostic(None, &msg_only_body)
                    .contains("advised retry wait (56.0s)")
            );

            assert!(
                probe_advised_429_fast_fail_diagnostic(None, "Throttled: please retry in 0.08s.")
                    .contains("advised retry wait (0.1s)")
            );
            assert!(
                probe_advised_429_fast_fail_diagnostic(None, "Overloaded, retry after 250ms")
                    .contains("advised retry wait (0.2s)")
            );
        }
    }

    mod quota_guardrails_and_classification {
        use super::*;

        #[test]
        fn test_hard_quota_and_max_backoff_ceiling_fail_fast_without_sleep() {
            let policy = RetryPolicy::default();

            let zero_limit_body = r#"{"error":{"message":"Quota exceeded for metric: limit: 0, model: gemini-4-carbon"}}"#;
            assert!(is_hard_quota_exhausted(zero_limit_body));
            assert!(matches!(
                classify_http_retry_disposition(
                    &HttpErrorSample {
                        status_code: 429,
                        retry_after_header: None,
                        body: zero_limit_body,
                        completed_attempts: 1,
                        now_unix_ms: 0,
                        jitter_seed: 0,
                    },
                    &policy,
                ),
                HttpRetryDisposition::FailFast {
                    diagnostic_suffix: Some(_)
                }
            ));

            let daily_body = r#"{"error":{"message":"GenerateRequestsPerDayPerProjectPerModel quota exceeded"}}"#;
            assert!(is_hard_quota_exhausted(daily_body));
            assert!(matches!(
                classify_http_retry_disposition(
                    &HttpErrorSample {
                        status_code: 429,
                        retry_after_header: None,
                        body: daily_body,
                        completed_attempts: 1,
                        now_unix_ms: 0,
                        jitter_seed: 0,
                    },
                    &policy,
                ),
                HttpRetryDisposition::FailFast {
                    diagnostic_suffix: Some(_)
                }
            ));

            // 120s exceeds default 90s ceiling -> fast-fail on Attempt 1.
            let over_cap = r#"{"error":{"message":"Please retry in 120s"}}"#;
            assert!(matches!(
                classify_http_retry_disposition(
                    &HttpErrorSample {
                        status_code: 429,
                        retry_after_header: None,
                        body: over_cap,
                        completed_attempts: 1,
                        now_unix_ms: 0,
                        jitter_seed: 0,
                    },
                    &policy,
                ),
                HttpRetryDisposition::FailFast {
                    diagnostic_suffix: Some(_)
                }
            ));

            // 56s TPM window is <= 90s ceiling -> retryable + updates origin cooldown.
            let tpm_body = r#"{"error":{"message":"limit: 1000000 input tokens per minute. Please retry in 56s"}}"#;
            assert!(!is_hard_quota_exhausted(tpm_body));
            assert_eq!(
                classify_http_retry_disposition(
                    &HttpErrorSample {
                        status_code: 429,
                        retry_after_header: None,
                        body: tpm_body,
                        completed_attempts: 1,
                        now_unix_ms: 0,
                        jitter_seed: 0,
                    },
                    &policy,
                ),
                HttpRetryDisposition::Retry {
                    wait: Duration::from_secs(56),
                    update_origin_cooldown: true,
                    reason: "HTTP 429 rate limit".to_string(),
                }
            );

            // HTTP 501 Not Implemented (e.g. non-decision GGUF loaded in llama-server) must fail fast without retry.
            assert_eq!(
                classify_http_retry_disposition(
                    &HttpErrorSample {
                        status_code: 501,
                        retry_after_header: None,
                        body: r#"{"error":{"code":501,"message":"This model is not a decision model"}}"#,
                        completed_attempts: 1,
                        now_unix_ms: 0,
                        jitter_seed: 0,
                    },
                    &policy,
                ),
                HttpRetryDisposition::FailFast {
                    diagnostic_suffix: None,
                }
            );
        }

        #[test]
        fn test_origin_authority_normalizes_paths_and_isolates_loopback_ports() {
            let (k1, h1) = extract_origin_key_and_host(
                "https://generativelanguage.googleapis.com/v1beta/models/gemini-4-carbon:generateContent",
            );
            let (k2, h2) = extract_origin_key_and_host(
                "https://generativelanguage.googleapis.com/v1beta/decisions",
            );
            assert_eq!(k1, "https://generativelanguage.googleapis.com");
            assert_eq!(k1, k2);
            assert_eq!(h1, "generativelanguage.googleapis.com");
            assert_eq!(h1, h2);

            let (p1, _) = extract_origin_key_and_host("http://127.0.0.1:41001/v1beta/decisions");
            let (p2, _) = extract_origin_key_and_host("http://127.0.0.1:41002/v1beta/decisions");
            assert_ne!(p1, p2);
        }
    }
}
