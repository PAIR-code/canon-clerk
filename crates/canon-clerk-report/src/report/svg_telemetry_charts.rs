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

//! Pure Rust inline SVG emitters for Execution Waterfall, Token Volume by Stage, and Effective Burst Rate (TPM).

use super::svg_charts::{escape_xml, format_ms};
use super::telemetry_join::{StageTiming, TelemetrySummary};
use crate::telemetry::PipelineStage;
use std::fmt::Write as _;

const CHART_WIDTH: f64 = 540.0;
const PAD_L: f64 = 78.0;
const PAD_T: f64 = 16.0;
const PAD_B: f64 = 32.0;
const ROW_H: f64 = 34.0;

fn visible_stages(telemetry: &TelemetrySummary) -> Vec<&StageTiming> {
    telemetry
        .stages
        .iter()
        .filter(|s| s.stage != PipelineStage::Configure || s.duration_ms > 0)
        .collect()
}

/// Emits a pure inline `<svg>` stage execution latency & token waterfall from `--telemetry`.
pub(crate) fn render_waterfall_svg(telemetry: &TelemetrySummary) -> String {
    let stages = visible_stages(telemetry);
    if stages.is_empty() {
        return "<p class=\"sub\">No stage timings recorded in telemetry log.</p>".to_string();
    }
    let pad_r = 98.0_f64;
    let height = PAD_T + PAD_B + (stages.len() as f64) * ROW_H;
    let plot_w = CHART_WIDTH - PAD_L - pad_r;
    let total_ms = telemetry.total_duration_ms.max(1) as f64;
    let sx = |ms: u64| PAD_L + (ms as f64 / total_ms).min(1.0) * plot_w;

    let mut svg = format!(
        "<svg viewBox=\"0 0 {CHART_WIDTH:.0} {height:.0}\" role=\"img\" aria-label=\"Execution Waterfall\">"
    );
    for frac in [0.0_f64, 0.25, 0.50, 0.75, 1.0] {
        let x = PAD_L + frac * plot_w;
        let dash = if frac == 0.0 {
            ""
        } else {
            " stroke-dasharray=\"2,3\""
        };
        let _ = write!(
            svg,
            "<line x1=\"{x:.1}\" y1=\"{PAD_T:.1}\" x2=\"{x:.1}\" y2=\"{:.1}\" stroke=\"var(--border)\" stroke-width=\"1\"{dash} />",
            height - PAD_B
        );
        let tick_ms = (frac * total_ms) as u64;
        let _ = write!(
            svg,
            "<text x=\"{x:.1}\" y=\"{:.1}\" text-anchor=\"middle\" fill=\"var(--muted)\" font-size=\"10.5\" font-family=\"ui-monospace,monospace\">{}</text>",
            height - 11.0,
            format_ms(tick_ms)
        );
    }

    for (idx, st) in stages.iter().enumerate() {
        let y = PAD_T + (idx as f64) * ROW_H + 5.0;
        let bh = ROW_H - 10.0;
        let x = sx(st.start_offset_ms);
        let w = (sx(st.start_offset_ms.saturating_add(st.duration_ms)) - x).max(4.0);
        let tip = escape_xml(&format!(
            "{}: {} · {} call(s) · prompt {} · output {}",
            st.stage.as_str(),
            format_ms(st.duration_ms),
            st.call_count,
            st.prompt_tokens,
            st.completion_tokens
        ));
        let _ = write!(
            svg,
            "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"var(--fg)\" font-size=\"11.5\" font-weight=\"600\" font-family=\"ui-monospace,monospace\">{}</text>",
            PAD_L - 8.0,
            y + bh / 2.0 + 4.0,
            st.stage.as_str()
        );
        let _ = write!(
            svg,
            "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{w:.1}\" height=\"{bh:.1}\" rx=\"4\" fill=\"var(--muted)\" opacity=\"0.65\" class=\"wf-bar\" data-tip=\"{tip}\" />"
        );
        let tok = if st.total_tokens > 0 {
            format!("{:.1}k tok", st.total_tokens as f64 / 1000.0)
        } else {
            "0 tok".to_string()
        };
        let _ = write!(
            svg,
            "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"var(--muted)\" font-size=\"10.5\" font-family=\"ui-monospace,monospace\">{} · {tok}</text>",
            CHART_WIDTH - 6.0,
            y + bh / 2.0 + 4.0,
            format_ms(st.duration_ms)
        );
    }

    svg.push_str("</svg>");
    svg
}

/// Computes effective burst throughput in tokens per minute, guarding against zero duration.
pub(crate) fn stage_burst_tpm(total_tokens: u64, duration_ms: u64) -> f64 {
    if total_tokens == 0 || duration_ms == 0 {
        return 0.0;
    }
    (total_tokens as f64) / (duration_ms as f64 / 60_000.0)
}

fn format_compact_count(value: f64) -> String {
    if value >= 1_000_000.0 {
        format!("{:.1}M", value / 1_000_000.0)
    } else if value >= 1_000.0 {
        format!("{:.1}k", value / 1_000.0)
    } else {
        format!("{:.0}", value)
    }
}

fn format_call_count(calls: usize) -> String {
    if calls == 1 {
        "1 call".to_string()
    } else {
        format!("{calls} calls")
    }
}

/// Emits a pure inline `<svg>` horizontal stacked bar chart of Prompt vs. Output/Reasoning tokens.
pub(crate) fn render_token_volume_svg(telemetry: &TelemetrySummary) -> String {
    let stages = visible_stages(telemetry);
    if stages.is_empty() {
        return "<p class=\"sub\">No stage token metrics recorded in telemetry log.</p>"
            .to_string();
    }
    let pad_r = 92.0_f64;
    let height = PAD_T + PAD_B + (stages.len() as f64) * ROW_H;
    let plot_w = CHART_WIDTH - PAD_L - pad_r;
    let max_tok = stages
        .iter()
        .map(|s| {
            let output_reasoning = s.completion_tokens.saturating_add(s.reasoning_tokens);
            s.prompt_tokens
                .saturating_add(output_reasoning)
                .max(s.total_tokens)
        })
        .max()
        .unwrap_or(0)
        .max(1) as f64;

    let mut svg = format!(
        "<svg viewBox=\"0 0 {CHART_WIDTH:.0} {height:.0}\" role=\"img\" aria-label=\"Token Volume by Stage\">"
    );
    write_axis_grid(&mut svg, plot_w, height, max_tok);

    for (idx, st) in stages.iter().enumerate() {
        let y = PAD_T + (idx as f64) * ROW_H + 5.0;
        let bh = ROW_H - 10.0;
        let output_reasoning = st.completion_tokens.saturating_add(st.reasoning_tokens);
        let total = st
            .prompt_tokens
            .saturating_add(output_reasoning)
            .max(st.total_tokens);
        let tip = escape_xml(&format!(
            "{}: {} tok (prompt {} · completion {} · reasoning {})",
            st.stage.as_str(),
            total,
            st.prompt_tokens,
            st.completion_tokens,
            st.reasoning_tokens
        ));

        write_stage_label(&mut svg, st.stage.as_str(), y, bh);

        let prompt_w = if st.prompt_tokens > 0 {
            ((st.prompt_tokens as f64 / max_tok) * plot_w)
                .max(3.0)
                .min(plot_w)
        } else {
            0.0
        };
        let out_w = if output_reasoning > 0 {
            let remaining = (plot_w - prompt_w).max(0.0);
            ((output_reasoning as f64 / max_tok) * plot_w)
                .max(3.0)
                .min(remaining)
        } else {
            0.0
        };

        if prompt_w > 0.0 {
            let _ = write!(
                svg,
                "<rect x=\"{PAD_L:.1}\" y=\"{y:.1}\" width=\"{prompt_w:.1}\" height=\"{bh:.1}\" rx=\"3\" fill=\"var(--muted)\" opacity=\"0.65\" class=\"wf-bar\" data-tip=\"{tip}\" />"
            );
        }
        if out_w > 0.0 {
            let out_x = PAD_L + prompt_w;
            let _ = write!(
                svg,
                "<rect x=\"{out_x:.1}\" y=\"{y:.1}\" width=\"{out_w:.1}\" height=\"{bh:.1}\" rx=\"3\" fill=\"var(--chart-2)\" opacity=\"0.9\" class=\"wf-bar\" data-tip=\"{tip}\" />"
            );
        }

        let right_lbl = if total > 0 {
            format!("{} tok", format_compact_count(total as f64))
        } else {
            "0 tok".to_string()
        };
        write_right_annotation(&mut svg, &right_lbl, y, bh);
    }

    svg.push_str("</svg>");
    svg
}

/// Emits a pure inline `<svg>` horizontal bar chart of Effective Burst Rate (TPM) by stage.
pub(crate) fn render_burst_tpm_svg(telemetry: &TelemetrySummary) -> String {
    let stages = visible_stages(telemetry);
    if stages.is_empty() {
        return "<p class=\"sub\">No stage throughput metrics recorded in telemetry log.</p>"
            .to_string();
    }
    let pad_r = 132.0_f64;
    let height = PAD_T + PAD_B + (stages.len() as f64) * ROW_H;
    let plot_w = CHART_WIDTH - PAD_L - pad_r;
    let tpms: Vec<f64> = stages
        .iter()
        .map(|s| stage_burst_tpm(s.total_tokens, s.duration_ms))
        .collect();
    let max_tpm = tpms.iter().copied().fold(0.0_f64, f64::max).max(1.0);

    let mut svg = format!(
        "<svg viewBox=\"0 0 {CHART_WIDTH:.0} {height:.0}\" role=\"img\" aria-label=\"Effective Burst Rate TPM by Stage\">"
    );
    write_axis_grid(&mut svg, plot_w, height, max_tpm);

    for (idx, (st, &tpm)) in stages.iter().zip(tpms.iter()).enumerate() {
        let y = PAD_T + (idx as f64) * ROW_H + 5.0;
        let bh = ROW_H - 10.0;
        let calls_lbl = format_call_count(st.call_count);
        let tpm_lbl = if tpm > 0.0 {
            format!("{} TPM", format_compact_count(tpm))
        } else {
            "0 TPM".to_string()
        };
        let tip = escape_xml(&format!(
            "{}: {tpm_lbl} ({} tok / {} · {calls_lbl})",
            st.stage.as_str(),
            st.total_tokens,
            format_ms(st.duration_ms)
        ));

        write_stage_label(&mut svg, st.stage.as_str(), y, bh);

        if tpm > 0.0 {
            let w = ((tpm / max_tpm) * plot_w).max(4.0).min(plot_w);
            let _ = write!(
                svg,
                "<rect x=\"{PAD_L:.1}\" y=\"{y:.1}\" width=\"{w:.1}\" height=\"{bh:.1}\" rx=\"4\" fill=\"var(--muted)\" opacity=\"0.65\" class=\"wf-bar\" data-tip=\"{tip}\" />"
            );
        }

        let right_lbl = if tpm > 0.0 {
            format!("{calls_lbl} · {tpm_lbl}")
        } else if st.call_count > 0 {
            format!("{calls_lbl} · 0 TPM")
        } else {
            "0 TPM".to_string()
        };
        write_right_annotation(&mut svg, &right_lbl, y, bh);
    }

    svg.push_str("</svg>");
    svg
}

fn write_axis_grid(svg: &mut String, plot_w: f64, height: f64, max_val: f64) {
    for frac in [0.0_f64, 0.25, 0.50, 0.75, 1.0] {
        let x = PAD_L + frac * plot_w;
        let dash = if frac == 0.0 {
            ""
        } else {
            " stroke-dasharray=\"2,3\""
        };
        let _ = write!(
            svg,
            "<line x1=\"{x:.1}\" y1=\"{PAD_T:.1}\" x2=\"{x:.1}\" y2=\"{:.1}\" stroke=\"var(--border)\" stroke-width=\"1\"{dash} />",
            height - PAD_B
        );
        let tick_lbl = format_compact_count(frac * max_val);
        let _ = write!(
            svg,
            "<text x=\"{x:.1}\" y=\"{:.1}\" text-anchor=\"middle\" fill=\"var(--muted)\" font-size=\"10.5\" font-family=\"ui-monospace,monospace\">{tick_lbl}</text>",
            height - 11.0
        );
    }
}

fn write_stage_label(svg: &mut String, name: &str, y: f64, bh: f64) {
    let _ = write!(
        svg,
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"var(--fg)\" font-size=\"11.5\" font-weight=\"600\" font-family=\"ui-monospace,monospace\">{name}</text>",
        PAD_L - 8.0,
        y + bh / 2.0 + 4.0
    );
}

fn write_right_annotation(svg: &mut String, text: &str, y: f64, bh: f64) {
    let escaped = escape_xml(text);
    let _ = write!(
        svg,
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"var(--muted)\" font-size=\"10.5\" font-family=\"ui-monospace,monospace\">{escaped}</text>",
        CHART_WIDTH - 6.0,
        y + bh / 2.0 + 4.0
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_telemetry() -> TelemetrySummary {
        TelemetrySummary {
            stages: vec![
                StageTiming {
                    stage: PipelineStage::Discover,
                    start_offset_ms: 0,
                    duration_ms: 12,
                    prompt_tokens: 0,
                    completion_tokens: 0,
                    reasoning_tokens: 0,
                    total_tokens: 0,
                    call_count: 0,
                },
                StageTiming {
                    stage: PipelineStage::Vet,
                    start_offset_ms: 12,
                    duration_ms: 2_000,
                    prompt_tokens: 100_000,
                    completion_tokens: 0,
                    reasoning_tokens: 0,
                    total_tokens: 100_000,
                    call_count: 15,
                },
                StageTiming {
                    stage: PipelineStage::Audit,
                    start_offset_ms: 2_012,
                    duration_ms: 10_000,
                    prompt_tokens: 20_000,
                    completion_tokens: 3_000,
                    reasoning_tokens: 2_000,
                    total_tokens: 25_000,
                    call_count: 1,
                },
            ],
            total_duration_ms: 12_012,
            total_tokens: 125_000,
            total_completion_tokens: 3_000,
        }
    }

    #[test]
    fn test_token_volume_chart_renders_zero_and_stacked_prompt_output_reasoning() {
        let svg = render_token_volume_svg(&sample_telemetry());
        assert!(svg.contains("aria-label=\"Token Volume by Stage\""));
        assert!(svg.contains(">0 tok<"), "zero-token stage shows 0 tok");
        assert!(svg.contains(">100.0k tok<"));
        assert!(svg.contains(">25.0k tok<"));
        // Audit stage has both prompt (muted) and output+reasoning (chart-2) segments
        assert!(svg.contains("fill=\"var(--muted)\""));
        assert!(svg.contains("fill=\"var(--chart-2)\""));
        assert!(
            svg.contains("audit: 25000 tok (prompt 20000 · completion 3000 · reasoning 2000)"),
            "tooltip breaks down prompt, completion, and reasoning tokens"
        );
    }

    #[test]
    fn test_burst_tpm_chart_computes_throughput_and_guards_zero_duration() {
        assert_eq!(stage_burst_tpm(50_000, 0), 0.0);
        assert_eq!(stage_burst_tpm(0, 1_000), 0.0);
        assert!((stage_burst_tpm(100_000, 2_000) - 3_000_000.0).abs() < 1.0);

        let mut tel = sample_telemetry();
        tel.stages.push(StageTiming {
            stage: PipelineStage::Docket,
            start_offset_ms: 12_012,
            duration_ms: 0,
            prompt_tokens: 5_000,
            completion_tokens: 0,
            reasoning_tokens: 0,
            total_tokens: 5_000,
            call_count: 2,
        });

        let svg = render_burst_tpm_svg(&tel);
        assert!(svg.contains("aria-label=\"Effective Burst Rate TPM by Stage\""));
        assert!(svg.contains("15 calls · 3.0M TPM"));
        assert!(svg.contains("1 call · 150.0k TPM"));
        assert!(
            svg.contains("2 calls · 0 TPM"),
            "duration_ms == 0 guarded cleanly"
        );
        assert!(svg.contains(">0 TPM<"), "non-LLM stage shows 0 TPM");
        assert!(!svg.contains("NaN") && !svg.contains("inf"));
    }
}
