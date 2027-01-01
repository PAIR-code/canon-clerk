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

//! Markdown rendering for `trial` stage golden calibration reports.

use super::TrialCalibrationReport;
use std::fmt::Write as _;

fn fmt_opt(val: Option<f64>) -> String {
    val.map_or_else(|| "n/a".to_string(), |v| format!("{v:.3}"))
}

/// Renders a human-readable Markdown summary of a [`TrialCalibrationReport`].
#[must_use]
pub(crate) fn render_trial_calibration_markdown(report: &TrialCalibrationReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Trial Stage Golden Calibration Report\n");
    let _ = writeln!(out, "- **Model:** `{}`", report.model);
    let _ = writeln!(
        out,
        "- **Active Threshold Band:** `clear >= {:.2}`, `fail >= {:.2}`",
        report.band.clear_threshold, report.band.fail_threshold
    );
    let _ = writeln!(
        out,
        "- **Anchor Localization Hit@1:** `{}/{}`",
        report.localization_hits, report.localization_total
    );

    let _ = writeln!(out, "\n## Affirmative-Polarity Noul Separation\n");
    let _ = writeln!(
        out,
        "| Noul Family | AUROC | Mean Pos | Mean Neg | Margin |"
    );
    let _ = writeln!(out, "| :--- | ---: | ---: | ---: | ---: |");
    let _ = writeln!(
        out,
        "| `violates` (violation vs. cleared) | {} | {} | {} | {} |",
        fmt_opt(report.violates_metrics.auroc),
        fmt_opt(report.violates_metrics.mean_positive),
        fmt_opt(report.violates_metrics.mean_negative),
        fmt_opt(report.violates_metrics.mean_margin),
    );
    let _ = writeln!(
        out,
        "| `compliant` (cleared vs. violation) | {} | {} | {} | {} |",
        fmt_opt(report.compliant_metrics.auroc),
        fmt_opt(report.compliant_metrics.mean_positive),
        fmt_opt(report.compliant_metrics.mean_negative),
        fmt_opt(report.compliant_metrics.mean_margin),
    );

    let _ = writeln!(out, "\n## Threshold-Band Sweep (`vet_contested` Cases)\n");
    let _ = writeln!(
        out,
        "| Clear >= | Fail >= | Viol -> Fail | Viol -> Esc | Viol -> Clear (FN) | FA -> Clear | FA -> Esc | FA -> Fail (FP) |"
    );
    let _ = writeln!(
        out,
        "| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
    );
    for row in &report.sweep {
        let _ = writeln!(
            out,
            "| {:.2} | {:.2} | {} | {} | {} | {} | {} | {} |",
            row.band.clear_threshold,
            row.band.fail_threshold,
            row.violations_failed,
            row.violations_escalated,
            row.violations_cleared,
            row.false_alarms_cleared,
            row.false_alarms_escalated,
            row.false_alarms_failed,
        );
    }

    let _ = writeln!(out, "\n## Per-Case Results\n");
    let _ = writeln!(
        out,
        "| Case ID | Expected | Predicted | Compliant | Violates | Top Anchor | Hit |"
    );
    let _ = writeln!(out, "| :--- | :--- | :--- | ---: | ---: | :--- | :---: |");
    for c in &report.cases {
        let anchor_str = c.top_anchor.as_ref().map_or_else(
            || "-".to_string(),
            |a| {
                format!(
                    "{} (L{}..L{}, {:.2})",
                    a.span_id, a.range.start_line, a.range.end_line, a.violates_score
                )
            },
        );
        let hit_str = match c.anchor_hit {
            Some(true) => "yes",
            Some(false) => "no",
            None => "-",
        };
        let _ = writeln!(
            out,
            "| `{}` | `{:?}` | `{:?}` | {:.3} | {:.3} | {} | {} |",
            c.id,
            c.expected_outcome,
            c.predicted,
            c.compliant_score,
            c.effective_violates_score,
            anchor_str,
            hit_str,
        );
    }

    out
}
