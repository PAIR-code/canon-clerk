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

//! Terminal 10-stage Funnel Provenance receipt and `stylish`/`compact`/`json`/`github` output formatters for `canon-clerk audit`.

use super::github_check::{append_github_step_summary, resolve_markdown_repo_context};
use super::guards::AuditCascadeThresholds;
use super::{AuditArgs, AuditFormat};
use crate::caseload::{
    AnnotationLevel, Caseload, CaseloadVerdict, CodeAnnotation, HeuristicNode, VerdictStatus,
};
use crate::cli::CliError;
use crate::cli::args::SortOrder;
use crate::cli::provenance::{
    StageDisposition, write_admit_provenance, write_audit_provenance,
    write_closure_configure_provenance, write_discover_provenance, write_dismiss_provenance,
    write_docket_provenance, write_filing_intake_provenance, write_trial_provenance,
    write_validate_provenance, write_vet_provenance,
};
use crate::cli::telemetry::resolve_verbose_flag;
use crate::github::GithubCheckTarget;
use crate::telemetry::TelemetryEvent;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

/// Complete provenance watermarks across the 10-stage `[intake, discover, validate, configure, docket, admit, dismiss, vet, trial, audit]` closure.
#[derive(Debug, Clone, Copy)]
pub(super) struct AuditWatermarks {
    pub intake: StageDisposition,
    pub discover: StageDisposition,
    pub validate: StageDisposition,
    pub configure: StageDisposition,
    pub docket: StageDisposition,
    pub admit: StageDisposition,
    pub dismiss: StageDisposition,
    pub vet: StageDisposition,
    pub trial: StageDisposition,
    pub audit: StageDisposition,
    pub total_workspace_canons: Option<usize>,
    pub docket_threshold: f64,
    pub admit_threshold: f64,
    pub vet_threshold: f64,
    pub trial_clear_threshold: f64,
    pub trial_fail_threshold: f64,
    pub audit_threshold: f64,
}

impl AuditWatermarks {
    pub(super) const fn pre_populated(
        thresholds: AuditCascadeThresholds,
        vet_was_present: bool,
        trial_was_present: bool,
    ) -> Self {
        Self {
            intake: StageDisposition::PrePopulated,
            discover: StageDisposition::PrePopulated,
            validate: StageDisposition::PrePopulated,
            configure: StageDisposition::PrePopulated,
            docket: StageDisposition::PrePopulated,
            admit: StageDisposition::PrePopulated,
            dismiss: StageDisposition::PrePopulated,
            vet: if vet_was_present {
                StageDisposition::PrePopulated
            } else {
                StageDisposition::SkippedAbsentVetting
            },
            trial: if trial_was_present {
                StageDisposition::PrePopulated
            } else {
                StageDisposition::SkippedAbsentTrial
            },
            audit: StageDisposition::PrePopulated,
            total_workspace_canons: None,
            docket_threshold: thresholds.docket_threshold,
            admit_threshold: thresholds.admit_threshold,
            vet_threshold: thresholds.vet_threshold,
            trial_clear_threshold: thresholds.trial_thresholds.clear_threshold,
            trial_fail_threshold: thresholds.trial_thresholds.fail_threshold,
            audit_threshold: thresholds.audit_threshold,
        }
    }

    pub(super) const fn zero_candidates(
        intake: StageDisposition,
        total_workspace_canons: Option<usize>,
        thresholds: AuditCascadeThresholds,
    ) -> Self {
        Self {
            intake,
            discover: StageDisposition::ZeroCandidateShortCircuit,
            validate: StageDisposition::SkippedZeroCandidates,
            configure: StageDisposition::SkippedZeroCandidates,
            docket: StageDisposition::SkippedZeroCandidates,
            admit: StageDisposition::SkippedZeroCandidates,
            dismiss: StageDisposition::SkippedZeroCandidates,
            vet: StageDisposition::SkippedZeroCandidates,
            trial: StageDisposition::SkippedZeroCandidates,
            audit: StageDisposition::SkippedZeroCandidates,
            total_workspace_canons,
            docket_threshold: thresholds.docket_threshold,
            admit_threshold: thresholds.admit_threshold,
            vet_threshold: thresholds.vet_threshold,
            trial_clear_threshold: thresholds.trial_thresholds.clear_threshold,
            trial_fail_threshold: thresholds.trial_thresholds.fail_threshold,
            audit_threshold: thresholds.audit_threshold,
        }
    }

    pub(super) const fn validation_failed(
        intake: StageDisposition,
        discover: StageDisposition,
        total_workspace_canons: Option<usize>,
        thresholds: AuditCascadeThresholds,
    ) -> Self {
        Self {
            intake,
            discover,
            validate: StageDisposition::ValidationFailed,
            configure: StageDisposition::SkippedValidationFailed,
            docket: StageDisposition::SkippedValidationFailed,
            admit: StageDisposition::SkippedValidationFailed,
            dismiss: StageDisposition::SkippedValidationFailed,
            vet: StageDisposition::SkippedValidationFailed,
            trial: StageDisposition::SkippedValidationFailed,
            audit: StageDisposition::SkippedValidationFailed,
            total_workspace_canons,
            docket_threshold: thresholds.docket_threshold,
            admit_threshold: thresholds.admit_threshold,
            vet_threshold: thresholds.vet_threshold,
            trial_clear_threshold: thresholds.trial_thresholds.clear_threshold,
            trial_fail_threshold: thresholds.trial_thresholds.fail_threshold,
            audit_threshold: thresholds.audit_threshold,
        }
    }
}

pub(super) fn resolve_effective_format(
    args: &AuditArgs,
    env: &BTreeMap<String, String>,
) -> AuditFormat {
    if args.io.json {
        AuditFormat::Json
    } else if let Some(explicit) = args.format {
        explicit
    } else if env.get("GITHUB_ACTIONS").map(String::as_str) == Some("true")
        && !args.github_check.publish_github_check
    {
        AuditFormat::Github
    } else {
        AuditFormat::Stylish
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct AuditSummaryLinks<'a> {
    pub github_target: Option<&'a GithubCheckTarget>,
    pub report_url: Option<&'a str>,
}

pub(super) fn render_audit_output(
    args: &AuditArgs,
    caseload: &Caseload,
    watermarks: &AuditWatermarks,
    telemetry_events: Option<&[TelemetryEvent]>,
    summary_links: AuditSummaryLinks<'_>,
    env: &BTreeMap<String, String>,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let verbose = resolve_verbose_flag(args.verbose, env)?;
    let effective_format = resolve_effective_format(args, env);

    match effective_format {
        AuditFormat::Json => {
            let serialized = serde_json::to_string_pretty(caseload).map_err(|err| {
                CliError::runtime(format!("Failed to serialize Caseload JSON: {err}"))
            })?;
            writeln!(stdout, "{serialized}")
                .map_err(|err| CliError::runtime(format!("Failed to write to stdout: {err}")))?;
        }
        AuditFormat::Compact => {
            if let Some(verdict) = &caseload.verdict {
                render_compact_output(verdict, args.sort, stdout).map_err(|err| {
                    CliError::runtime(format!("Failed to write compact output: {err}"))
                })?;
            }
        }
        AuditFormat::Github => {
            if let Some(verdict) = &caseload.verdict {
                render_github_annotations(verdict, stdout).map_err(|err| {
                    CliError::runtime(format!("Failed to write GitHub annotations: {err}"))
                })?;
            }
        }
        AuditFormat::Stylish => {
            render_stylish_output(caseload, watermarks, verbose, args.sort, stdout).map_err(
                |err| CliError::runtime(format!("Failed to write stylish output: {err}")),
            )?;
        }
    }

    if (effective_format == AuditFormat::Github || args.github_check.publish_github_check)
        && let Some(summary_path) = env
            .get("GITHUB_STEP_SUMMARY")
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
    {
        let repo_ctx = resolve_markdown_repo_context(args, summary_links.github_target, env);
        let _ = append_github_step_summary(
            Path::new(summary_path),
            caseload,
            telemetry_events,
            summary_links.report_url,
            repo_ctx.as_ref(),
        );
    }

    Ok(())
}

fn render_compact_output(
    verdict: &CaseloadVerdict,
    sort: SortOrder,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    let mut adjudications: Vec<_> = verdict
        .adjudications
        .iter()
        .filter(|adj| adj.status != VerdictStatus::Pass)
        .collect();
    if sort != SortOrder::Canon {
        adjudications.sort_by(|a, b| {
            sort.cmp_by_score(
                a.compliance_score,
                a.canon_path.as_str(),
                b.compliance_score,
                b.canon_path.as_str(),
            )
        });
    }
    for adj in adjudications {
        if adj.annotations.is_empty() {
            let summary = collapse_whitespace(&adj.compliance_summary);
            writeln!(
                stdout,
                "{}\t0:0\tfailure\t{}\t{summary}",
                adj.canon_path, adj.canon_path
            )?;
        } else {
            for ann in &adj.annotations {
                let col = ann.start_column.unwrap_or(1);
                let msg = collapse_whitespace(&ann.message);
                writeln!(
                    stdout,
                    "{}\t{}:{col}\t{}\t{}\t{msg}",
                    ann.path,
                    ann.start_line,
                    ann.annotation_level.as_str(),
                    adj.canon_path
                )?;
            }
        }
    }
    Ok(())
}

fn render_github_annotations(
    verdict: &CaseloadVerdict,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    for adj in &verdict.adjudications {
        for ann in &adj.annotations {
            writeln!(
                stdout,
                "{}",
                format_github_workflow_annotation(ann, &adj.canon_path)
            )?;
        }
    }
    Ok(())
}

pub(crate) fn format_github_workflow_annotation(
    ann: &CodeAnnotation,
    default_title: &str,
) -> String {
    let command = match ann.annotation_level {
        AnnotationLevel::Failure => "error",
        AnnotationLevel::Warning => "warning",
        AnnotationLevel::Notice => "notice",
    };
    let mut props = format!(
        "file={},line={},endLine={}",
        escape_workflow_property(&ann.path),
        ann.start_line,
        ann.end_line
    );
    if let Some(sc) = ann.start_column {
        props.push_str(&format!(",col={sc}"));
    }
    if let Some(ec) = ann.end_column {
        props.push_str(&format!(",endColumn={ec}"));
    }
    let title = ann.title.as_deref().unwrap_or(default_title);
    props.push_str(&format!(",title={}", escape_workflow_property(title)));

    let escaped_msg = escape_workflow_data(&ann.message);
    format!("::{command} {props}::{escaped_msg}")
}

fn escape_workflow_data(text: &str) -> String {
    text.replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

fn escape_workflow_property(text: &str) -> String {
    escape_workflow_data(text)
        .replace(':', "%3A")
        .replace(',', "%2C")
}

fn write_seven_stage_provenance(
    caseload: &Caseload,
    wm: &AuditWatermarks,
    out: &mut dyn Write,
) -> std::io::Result<()> {
    writeln!(out, "Pipeline Provenance:")?;
    write_filing_intake_provenance(caseload.intake.as_ref(), wm.intake, out)?;
    write_discover_provenance(
        caseload.discovery.as_ref(),
        wm.discover,
        wm.total_workspace_canons,
        out,
    )?;
    write_validate_provenance(caseload.validation.as_ref(), wm.validate, out)?;
    write_closure_configure_provenance(
        caseload,
        &[
            HeuristicNode::Docket,
            HeuristicNode::Admit,
            HeuristicNode::Dismiss,
            HeuristicNode::Vet,
            HeuristicNode::Trial,
            HeuristicNode::Audit,
        ],
        wm.configure,
        out,
    )?;
    write_docket_provenance(
        caseload.docket.as_ref(),
        wm.docket,
        wm.docket_threshold,
        out,
    )?;
    write_admit_provenance(
        caseload.evidence.as_ref(),
        wm.admit,
        wm.admit_threshold,
        out,
    )?;
    write_dismiss_provenance(caseload.dismissal.as_ref(), wm.dismiss, out)?;
    write_vet_provenance(
        caseload.vetting.as_ref(),
        caseload.evidence.as_ref(),
        wm.vet,
        wm.vet_threshold,
        out,
    )?;
    write_trial_provenance(
        caseload.trial.as_ref(),
        wm.trial,
        crate::caseload::TrialThresholdBand {
            clear_threshold: wm.trial_clear_threshold,
            fail_threshold: wm.trial_fail_threshold,
        },
        out,
    )?;
    write_audit_provenance(
        caseload.verdict.as_ref(),
        caseload.vetting.as_ref(),
        wm.audit,
        wm.audit_threshold,
        out,
    )?;
    Ok(())
}

fn render_stylish_output(
    caseload: &Caseload,
    wm: &AuditWatermarks,
    verbose: bool,
    sort: SortOrder,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    write_seven_stage_provenance(caseload, wm, stdout)?;
    writeln!(stdout)?;

    if let Some(verdict) = &caseload.verdict {
        write_verdict_report(verdict, verbose, sort, stdout)?;
    }

    Ok(())
}

fn write_verdict_report(
    verdict: &CaseloadVerdict,
    verbose: bool,
    sort: SortOrder,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    let banner = if verdict.is_pass() { "PASS" } else { "FAIL" };
    writeln!(stdout, "Verdict: {banner} ({})", verdict.summary)?;

    let mut adjudications: Vec<_> = verdict
        .adjudications
        .iter()
        .filter(|adj| verbose || adj.status != VerdictStatus::Pass)
        .collect();
    if sort != SortOrder::Canon {
        adjudications.sort_by(|a, b| {
            sort.cmp_by_score(
                a.compliance_score,
                a.canon_path.as_str(),
                b.compliance_score,
                b.canon_path.as_str(),
            )
        });
    }

    for adj in adjudications {
        writeln!(
            stdout,
            "  - {} [{}] (score: {:.2})",
            adj.canon_path,
            adj.status.as_str(),
            adj.compliance_score
        )?;
        writeln!(stdout, "      {}", adj.compliance_summary)?;
        if let Some(remediation) = adj
            .remediation
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let mut lines = remediation.lines();
            if let Some(first) = lines.next() {
                writeln!(stdout, "      Remediation: {first}")?;
                for line in lines {
                    writeln!(stdout, "                   {line}")?;
                }
            }
        }
        for ann in &adj.annotations {
            let col = ann.start_column.unwrap_or(1);
            let title = ann.title.as_deref().unwrap_or(adj.canon_path.as_str());
            writeln!(
                stdout,
                "      -> {}:{}:{col} [{}] ({title}): {}",
                ann.path,
                ann.start_line,
                ann.annotation_level.as_str(),
                ann.message
            )?;
        }
    }
    Ok(())
}

pub(super) fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod sort_tests {
    use super::*;
    use crate::caseload::CanonAdjudication;

    fn assert_in_order(haystack: &str, needles: &[&str]) {
        let mut cursor = 0usize;
        for needle in needles {
            let rel = haystack[cursor..]
                .find(needle)
                .unwrap_or_else(|| panic!("Expected '{needle}' after {cursor} in:\n{haystack}"));
            cursor += rel + needle.len();
        }
    }

    fn sample_thresholds() -> AuditCascadeThresholds {
        AuditCascadeThresholds {
            docket_threshold: 0.50,
            admit_threshold: 0.50,
            vet_threshold: 0.80,
            trial_thresholds: crate::caseload::TrialThresholdBand::default(),
            audit_threshold: 0.50,
        }
    }

    #[test]
    fn test_audit_render_sort_orders_stylish_compact_and_keeps_github_canonical() {
        let fail = |canon: &str, score: f64, file: &str, line: usize| CanonAdjudication {
            canon_path: canon.to_string(),
            compliance_summary: canon.to_string(),
            compliance_score: score,
            status: VerdictStatus::Fail,
            remediation: None,
            annotations: vec![CodeAnnotation {
                path: file.to_string(),
                start_line: line,
                end_line: line + 1,
                start_column: Some(1),
                end_column: None,
                annotation_level: AnnotationLevel::Failure,
                message: canon.to_string(),
                title: None,
            }],
        };
        let verdict = CaseloadVerdict::from_adjudications(vec![
            fail("a-mild.canon.md", 0.45, "src/a.rs", 1),
            fail("b-severe.canon.md", 0.10, "src/b.rs", 5),
        ]);
        let caseload = Caseload::default().with_verdict(verdict);
        let wm = AuditWatermarks::pre_populated(sample_thresholds(), true, true);
        let env = BTreeMap::new();

        let mut stylish = Vec::new();
        let stylish_args = AuditArgs {
            format: Some(AuditFormat::Stylish),
            sort: SortOrder::ScoreAsc,
            ..Default::default()
        };
        render_audit_output(
            &stylish_args,
            &caseload,
            &wm,
            None,
            AuditSummaryLinks::default(),
            &env,
            &mut stylish,
        )
        .expect("render stylish");
        assert_in_order(
            std::str::from_utf8(&stylish).expect("utf8"),
            &["b-severe.canon.md", "a-mild.canon.md"],
        );

        let mut compact = Vec::new();
        let compact_args = AuditArgs {
            format: Some(AuditFormat::Compact),
            sort: SortOrder::ScoreAsc,
            ..Default::default()
        };
        render_audit_output(
            &compact_args,
            &caseload,
            &wm,
            None,
            AuditSummaryLinks::default(),
            &env,
            &mut compact,
        )
        .expect("render compact");
        let lines: Vec<&str> = std::str::from_utf8(&compact)
            .expect("utf8")
            .lines()
            .collect();
        assert!(lines[0].contains("b-severe.canon.md"));
        assert!(lines[1].contains("a-mild.canon.md"));

        let summary_dir = tempfile::tempdir().expect("tempdir");
        let summary_path = summary_dir.path().join("step-summary.md");
        let mut gh_env = env.clone();
        gh_env.insert(
            "GITHUB_STEP_SUMMARY".to_string(),
            summary_path.display().to_string(),
        );
        let mut gh_buf = Vec::new();
        let gh_args = AuditArgs {
            format: Some(AuditFormat::Github),
            sort: SortOrder::ScoreAsc,
            ..Default::default()
        };
        render_audit_output(
            &gh_args,
            &caseload,
            &wm,
            None,
            AuditSummaryLinks::default(),
            &gh_env,
            &mut gh_buf,
        )
        .expect("render github");
        let gh_lines: Vec<&str> = std::str::from_utf8(&gh_buf)
            .expect("utf8")
            .lines()
            .collect();
        assert!(gh_lines[0].contains("a-mild.canon.md"));
        assert!(gh_lines[1].contains("b-severe.canon.md"));

        let md_summary = std::fs::read_to_string(&summary_path).expect("read step summary");
        assert_in_order(&md_summary, &["a-mild.canon.md", "b-severe.canon.md"]);
    }
}
