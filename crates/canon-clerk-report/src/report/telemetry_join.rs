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

//! Telemetry JSONL parsing, stage timing aggregation, and unified diff context extraction.

use crate::telemetry::{PipelineStage, TelemetryEvent};
use serde::Serialize;
use std::collections::BTreeMap;
use std::ops::RangeInclusive;

/// Aggregated stage-level wall-clock and token timing from `--telemetry`.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct StageTiming {
    /// Pipeline stage identifier.
    pub stage: PipelineStage,
    /// Start offset in milliseconds relative to the first `StageStart`.
    pub start_offset_ms: u64,
    /// Stage elapsed wall-clock duration in milliseconds.
    pub duration_ms: u64,
    /// Prompt tokens consumed in this stage.
    pub prompt_tokens: u64,
    /// Completion tokens generated in this stage.
    pub completion_tokens: u64,
    /// Reasoning tokens consumed in this stage.
    pub reasoning_tokens: u64,
    /// Total tokens consumed in this stage.
    pub total_tokens: u64,
    /// Number of `ModelCall` events observed in this stage.
    pub call_count: usize,
}

/// Optional operational telemetry summary joined from `--telemetry`.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct TelemetrySummary {
    /// Executed stage timings in canonical DAG order.
    pub stages: Vec<StageTiming>,
    /// Total pipeline wall-clock duration in milliseconds.
    pub total_duration_ms: u64,
    /// Total tokens across all executed stages.
    pub total_tokens: u64,
    /// Total completion (output) tokens across all executed stages.
    pub total_completion_tokens: u64,
}

/// Single line of unified diff context extracted around a `CodeAnnotation`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DiffContextLine {
    /// 1-based new-side line number.
    pub(super) line_number: usize,
    /// Unified diff prefix (`+` or ` `).
    pub(super) prefix: char,
    /// Line text without the leading diff marker.
    pub(super) text: String,
    /// Whether this line falls inside the annotation's `start_line..=end_line` span.
    pub(super) highlighted: bool,
}

/// Parses newline-delimited JSON (`JSONL`) telemetry events produced by `--log-file`.
///
/// Returned [`TelemetryEvent`] items are guaranteed to preserve the exact line order of `input`
/// (with blank lines skipped).
///
/// # Errors
/// Returns an `Err(String)` with the 1-based line number if any non-empty line fails
/// to deserialize as a valid [`TelemetryEvent`] JSON object.
pub fn parse_telemetry_jsonl(input: &str) -> Result<Vec<TelemetryEvent>, String> {
    let mut events = Vec::new();
    for (idx, raw) in input.lines().enumerate() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let event = serde_json::from_str::<TelemetryEvent>(trimmed).map_err(|err| {
            format!(
                "Invalid telemetry JSONL on line {}: {err}",
                idx.saturating_add(1)
            )
        })?;
        events.push(event);
    }
    Ok(events)
}

/// Extracts new-side context lines from a unified diff `patch` around `span` (`start_line..=end_line`).
pub(super) fn extract_diff_context(
    patch: &str,
    span: RangeInclusive<usize>,
    radius: usize,
) -> Vec<DiffContextLine> {
    let start_line = *span.start();
    let end_line = *span.end();
    let mut out = Vec::new();
    let mut current_new_line: Option<usize> = None;
    let lo = start_line.saturating_sub(radius);
    let hi = end_line.saturating_add(radius);

    for raw in patch.lines() {
        if let Some(hunk_start) = parse_hunk_new_start(raw) {
            current_new_line = Some(hunk_start);
            continue;
        }
        let Some(line_no) = current_new_line else {
            continue;
        };
        let mut chars = raw.chars();
        let prefix = chars.next().unwrap_or(' ');
        if prefix == '-' || prefix == '\\' {
            continue;
        }
        let text = if prefix == '+' || prefix == ' ' {
            chars.as_str().to_string()
        } else {
            raw.to_string()
        };
        if line_no >= lo && line_no <= hi {
            out.push(DiffContextLine {
                line_number: line_no,
                prefix: if prefix == '+' { '+' } else { ' ' },
                text,
                highlighted: line_no >= start_line && line_no <= end_line,
            });
        }
        current_new_line = Some(line_no.saturating_add(1));
    }
    out
}

fn parse_hunk_new_start(line: &str) -> Option<usize> {
    let rest = line.strip_prefix("@@ ")?;
    let plus_pos = rest.find('+')?;
    let after_plus = &rest[plus_pos + 1..];
    let digits: String = after_plus
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    if digits.is_empty() {
        return None;
    }
    digits.parse::<usize>().ok()
}

/// Summarizes stage timings and per-canon audit call metrics from telemetry events.
pub(crate) fn summarize_telemetry(
    events: &[TelemetryEvent],
) -> (Option<TelemetrySummary>, BTreeMap<String, (u64, u64)>) {
    if events.is_empty() {
        return (None, BTreeMap::new());
    }
    let mut cumulative_ms: u64 = 0;
    let mut call_counts = BTreeMap::<PipelineStage, usize>::new();
    let mut audit_calls = BTreeMap::<String, (u64, u64)>::new();
    let mut stages = Vec::new();
    let mut finish_total_ms = None;
    let mut finish_total_tokens = None;

    for ev in events {
        match ev {
            TelemetryEvent::ModelCall {
                stage,
                label,
                latency_ms,
                usage,
                ..
            } => {
                *call_counts.entry(*stage).or_insert(0) += 1;
                if *stage == PipelineStage::Audit && !label.is_empty() {
                    let entry = audit_calls.entry(label.clone()).or_insert((0, 0));
                    entry.0 = entry.0.saturating_add(*latency_ms);
                    entry.1 = entry.1.saturating_add(usage.total_tokens);
                }
            }
            TelemetryEvent::StageFinish {
                stage,
                duration_ms,
                usage,
            } => {
                let (pt, ct, rt, tt) = usage
                    .as_ref()
                    .map(|u| {
                        (
                            u.prompt_tokens,
                            u.completion_tokens,
                            u.reasoning_tokens,
                            u.total_tokens,
                        )
                    })
                    .unwrap_or((0, 0, 0, 0));
                let start_offset_ms = cumulative_ms;
                cumulative_ms = cumulative_ms.saturating_add(*duration_ms);
                stages.push(StageTiming {
                    stage: *stage,
                    start_offset_ms,
                    duration_ms: *duration_ms,
                    prompt_tokens: pt,
                    completion_tokens: ct,
                    reasoning_tokens: rt,
                    total_tokens: tt,
                    call_count: call_counts.get(stage).copied().unwrap_or(0),
                });
            }
            TelemetryEvent::PipelineFinish {
                total_duration_ms,
                total_tokens,
            } => {
                finish_total_ms = Some(*total_duration_ms);
                finish_total_tokens = Some(*total_tokens);
            }
            TelemetryEvent::StageStart { .. }
            | TelemetryEvent::StageProgress { .. }
            | TelemetryEvent::Thought { .. }
            | TelemetryEvent::ProviderRetry { .. } => {}
        }
    }

    if stages.is_empty() {
        return (None, audit_calls);
    }
    let total_completion_tokens = stages.iter().map(|s| s.completion_tokens).sum();
    let total_duration_ms = finish_total_ms.unwrap_or(cumulative_ms);
    let total_tokens =
        finish_total_tokens.unwrap_or_else(|| stages.iter().map(|s| s.total_tokens).sum());

    (
        Some(TelemetrySummary {
            stages,
            total_duration_ms,
            total_tokens,
            total_completion_tokens,
        }),
        audit_calls,
    )
}
