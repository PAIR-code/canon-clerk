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

//! Terminal Funnel Provenance receipt and `stylish`/`compact`/`json` output formatters for `canon-clerk apprise`.

use super::{AppriseArgs, AppriseFormat};
use crate::caseload::{
    ApprisalStatus, Caseload, CaseloadApprisal, CaseloadDiscovery, HeuristicNode,
};
use crate::cli::CliError;
use crate::cli::args::SortOrder;
use crate::cli::provenance::{
    StageDisposition, fast_forward_suffix, glyph_for, write_classify_provenance,
    write_closure_configure_provenance, write_discover_provenance, write_intent_intake_provenance,
    write_survey_provenance, write_validate_provenance,
};
use std::io::Write;

/// Named-field stage thresholds across the Apprisal Track (`classify` and `apprise`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct AppriseThresholds {
    pub classify: f64,
    pub apprise: f64,
}

/// Complete provenance watermarks across the `[intake, discover, validate, survey, configure, classify, apprise]` closure.
#[derive(Debug, Clone, Copy)]
pub(super) struct AppriseWatermarks {
    pub intake: StageDisposition,
    pub discover: StageDisposition,
    pub validate: StageDisposition,
    pub survey: StageDisposition,
    pub configure: StageDisposition,
    pub classify: StageDisposition,
    pub apprise: StageDisposition,
    pub total_workspace_canons: Option<usize>,
    pub thresholds: AppriseThresholds,
}

pub(super) fn render_apprise_output(
    args: &AppriseArgs,
    caseload: &Caseload,
    watermarks: &AppriseWatermarks,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let effective_format = if args.io.json {
        AppriseFormat::Json
    } else {
        args.format
    };

    match effective_format {
        AppriseFormat::Json => {
            let serialized = serde_json::to_string_pretty(caseload).map_err(|err| {
                CliError::runtime(format!("Failed to serialize Caseload JSON: {err}"))
            })?;
            writeln!(stdout, "{serialized}")
                .map_err(|err| CliError::runtime(format!("Failed to write to stdout: {err}")))?;
        }
        AppriseFormat::Compact => {
            if let Some(apprisal) = &caseload.apprisal {
                render_compact_output(apprisal, args.sort, stdout).map_err(|err| {
                    CliError::runtime(format!("Failed to write compact output: {err}"))
                })?;
            }
        }
        AppriseFormat::Stylish => {
            render_stylish_output(caseload, watermarks, args.sort, stdout).map_err(|err| {
                CliError::runtime(format!("Failed to write stylish output: {err}"))
            })?;
        }
    }

    Ok(())
}

fn render_compact_output(
    apprisal: &CaseloadApprisal,
    sort: SortOrder,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    let mut entries: Vec<_> = apprisal.assessments.iter().collect();
    if sort != SortOrder::Canon {
        entries.sort_by(|(a_ref, a), (b_ref, b)| {
            sort.cmp_by_score(
                a.apprisal_score,
                a_ref.as_str(),
                b.apprisal_score,
                b_ref.as_str(),
            )
        });
    }
    for (canon_ref, assessment) in entries {
        let single_line_summary = assessment
            .apprisal_summary
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        writeln!(
            stdout,
            "{canon_ref}\t{}\t{:.2}\t{single_line_summary}",
            assessment.apprisal_status.as_str(),
            assessment.apprisal_score
        )?;
    }
    Ok(())
}

fn render_stylish_output(
    caseload: &Caseload,
    wm: &AppriseWatermarks,
    sort: SortOrder,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    writeln!(stdout, "Pipeline Provenance:")?;
    write_intent_intake_provenance(caseload.intake.as_ref(), wm.intake, stdout)?;
    write_discover_provenance(
        caseload.discovery.as_ref(),
        wm.discover,
        wm.total_workspace_canons,
        stdout,
    )?;
    write_validate_provenance(caseload.validation.as_ref(), wm.validate, stdout)?;
    write_survey_provenance(caseload.survey.as_ref(), wm.survey, stdout)?;
    write_closure_configure_provenance(
        caseload,
        &[HeuristicNode::Classify, HeuristicNode::Apprise],
        wm.configure,
        stdout,
    )?;
    write_classify_provenance(
        caseload.classification.as_ref(),
        wm.classify,
        wm.thresholds.classify,
        stdout,
    )?;
    write_apprise_provenance(
        caseload.apprisal.as_ref(),
        caseload.classification.as_ref(),
        wm.apprise,
        wm.thresholds.apprise,
        stdout,
    )?;
    writeln!(stdout)?;

    if let Some(apprisal) = &caseload.apprisal {
        write_apprisal_summary(
            apprisal,
            caseload.discovery.as_ref(),
            wm.thresholds.apprise,
            sort,
            stdout,
        )?;
    }

    Ok(())
}

fn write_apprise_provenance(
    apprisal: Option<&CaseloadApprisal>,
    classification: Option<&crate::caseload::CaseloadClassification>,
    disp: StageDisposition,
    threshold: f64,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    match disp {
        StageDisposition::SkippedZeroCandidates => {
            writeln!(
                stdout,
                "  ⊘ apprise   : (fast-forward: zero candidate canons)"
            )
        }
        StageDisposition::SkippedValidationFailed => {
            writeln!(
                stdout,
                "  ⊘ apprise   : (fast-forward: canon validation failed)"
            )
        }
        StageDisposition::SkippedClassifyNonEligible => {
            let reason = classification.map_or("non_eligible", |c| c.outcome.as_str());
            writeln!(stdout, "  ⊘ apprise   : (fast-forward: {reason})")
        }
        StageDisposition::HaltedClassifyAdversarial => {
            writeln!(stdout, "  ⊘ apprise   : (halted: adversarial inquiry)")
        }
        _ => {
            let glyph = glyph_for(disp);
            let suffix = fast_forward_suffix(disp);
            let (applicable, dismissed) =
                apprisal.map_or((0, 0), |a| (a.applicable_count(), a.dismissed_count()));
            writeln!(
                stdout,
                "  {glyph} apprise   : {applicable} canon(s) applicable ({dismissed} dismissed, threshold {threshold:.2}){suffix}"
            )
        }
    }
}

fn write_apprisal_summary(
    apprisal: &CaseloadApprisal,
    discovery: Option<&CaseloadDiscovery>,
    threshold: f64,
    sort: SortOrder,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    let applicable = apprisal.applicable_count();
    let dismissed = apprisal.dismissed_count();
    writeln!(
        stdout,
        "Statutory Apprisal ({applicable} applicable, {dismissed} dismissed):"
    )?;

    if discovery.is_some_and(|d| d.candidate_canons.is_empty()) && apprisal.assessments.is_empty() {
        return writeln!(
            stdout,
            "  0 candidate canons governing target scope; no applicable statutory constraints."
        );
    }

    if applicable == 0 {
        return writeln!(
            stdout,
            "  No candidate canons claimed prospective jurisdiction at threshold {threshold:.2}."
        );
    }

    let mut applicable_entries: Vec<_> = apprisal
        .assessments
        .iter()
        .filter(|(_, assessment)| assessment.apprisal_status == ApprisalStatus::Applicable)
        .collect();
    if sort != SortOrder::Canon {
        applicable_entries.sort_by(|(a_ref, a), (b_ref, b)| {
            sort.cmp_by_score(
                a.apprisal_score,
                a_ref.as_str(),
                b.apprisal_score,
                b_ref.as_str(),
            )
        });
    }

    for (canon_ref, assessment) in applicable_entries {
        writeln!(
            stdout,
            "  - {canon_ref} [score: {:.2}]",
            assessment.apprisal_score
        )?;
        writeln!(stdout, "      {}", assessment.apprisal_summary)?;
    }
    Ok(())
}

pub(super) fn finish_zero_candidate_apprisal(
    args: &AppriseArgs,
    caseload_after_discover: Caseload,
    intake_disp: StageDisposition,
    total_workspace_canons: Option<usize>,
    thresholds: AppriseThresholds,
    stdout: &mut dyn Write,
) -> Result<Caseload, CliError> {
    let short_circuited = caseload_after_discover.with_apprisal(CaseloadApprisal::default());
    args.io.write_output_caseload(&short_circuited)?;
    let wm = AppriseWatermarks {
        intake: intake_disp,
        discover: StageDisposition::ZeroCandidateShortCircuit,
        validate: StageDisposition::SkippedZeroCandidates,
        survey: StageDisposition::SkippedZeroCandidates,
        configure: StageDisposition::SkippedZeroCandidates,
        classify: StageDisposition::SkippedZeroCandidates,
        apprise: StageDisposition::SkippedZeroCandidates,
        total_workspace_canons,
        thresholds,
    };
    render_apprise_output(args, &short_circuited, &wm, stdout)?;
    Ok(short_circuited)
}

pub(super) fn pre_populated_watermarks(thresholds: AppriseThresholds) -> AppriseWatermarks {
    AppriseWatermarks {
        intake: StageDisposition::PrePopulated,
        discover: StageDisposition::PrePopulated,
        validate: StageDisposition::PrePopulated,
        survey: StageDisposition::PrePopulated,
        configure: StageDisposition::PrePopulated,
        classify: StageDisposition::PrePopulated,
        apprise: StageDisposition::PrePopulated,
        total_workspace_canons: None,
        thresholds,
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal error rendering helper threading args, caseload, watermarks, thresholds, and stdout"
)]
pub(super) fn handle_validation_failure(
    args: &AppriseArgs,
    caseload: &Caseload,
    intake_disp: StageDisposition,
    discover_disp: StageDisposition,
    total_workspace_canons: Option<usize>,
    thresholds: AppriseThresholds,
    stdout: &mut dyn Write,
) -> Result<Caseload, CliError> {
    args.io.write_output_caseload(caseload)?;
    let wm = AppriseWatermarks {
        intake: intake_disp,
        discover: discover_disp,
        validate: StageDisposition::ValidationFailed,
        survey: StageDisposition::SkippedValidationFailed,
        configure: StageDisposition::SkippedValidationFailed,
        classify: StageDisposition::SkippedValidationFailed,
        apprise: StageDisposition::SkippedValidationFailed,
        total_workspace_canons,
        thresholds,
    };
    if args.io.json || args.format != AppriseFormat::Compact {
        render_apprise_output(args, caseload, &wm, stdout)?;
    }

    let total_errors: usize = caseload.validation.as_ref().map_or(1, |v| v.total_errors());
    Err(CliError::runtime(format!(
        "Candidate canon validation failed with {total_errors} error(s); aborting `apprise` before model spend.\n  \
         Hint: Run `canon-clerk validate` to inspect and repair malformed candidate canons."
    )))
}

#[cfg(test)]
mod sort_tests {
    use super::*;
    use crate::caseload::CanonApprisalAssessment;
    use std::collections::BTreeMap;

    fn assert_in_order(haystack: &str, needles: &[&str]) {
        let mut cursor = 0usize;
        for needle in needles {
            let rel = haystack[cursor..]
                .find(needle)
                .unwrap_or_else(|| panic!("Expected '{needle}' after {cursor} in:\n{haystack}"));
            cursor += rel + needle.len();
        }
    }

    #[test]
    fn test_apprise_render_sort_orders_stylish_and_compact() {
        let assessments = BTreeMap::from([
            (
                "a-low.canon.md".to_string(),
                CanonApprisalAssessment {
                    apprisal_summary: "low".to_string(),
                    apprisal_score: 0.60,
                    apprisal_status: ApprisalStatus::Applicable,
                },
            ),
            (
                "b-high.canon.md".to_string(),
                CanonApprisalAssessment {
                    apprisal_summary: "high".to_string(),
                    apprisal_score: 0.92,
                    apprisal_status: ApprisalStatus::Applicable,
                },
            ),
        ]);
        let caseload = Caseload::default().with_apprisal(CaseloadApprisal {
            assessments,
            threshold: Some(0.50),
        });
        let wm = pre_populated_watermarks(AppriseThresholds {
            classify: 0.50,
            apprise: 0.50,
        });

        let mut desc = Vec::new();
        let desc_args = AppriseArgs {
            sort: SortOrder::ScoreDesc,
            ..Default::default()
        };
        render_apprise_output(&desc_args, &caseload, &wm, &mut desc).expect("render stylish");
        assert_in_order(
            std::str::from_utf8(&desc).expect("utf8"),
            &["b-high.canon.md", "a-low.canon.md"],
        );

        let mut asc = Vec::new();
        let asc_args = AppriseArgs {
            format: AppriseFormat::Compact,
            sort: SortOrder::ScoreAsc,
            ..Default::default()
        };
        render_apprise_output(&asc_args, &caseload, &wm, &mut asc).expect("render compact");
        let lines: Vec<&str> = std::str::from_utf8(&asc).expect("utf8").lines().collect();
        assert!(lines[0].starts_with("a-low.canon.md\t"));
        assert!(lines[1].starts_with("b-high.canon.md\t"));
    }
}
