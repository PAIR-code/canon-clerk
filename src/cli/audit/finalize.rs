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

//! Terminal Caseload flushing, output rendering, GitHub Check publication, and exit-code finalization for `canon-clerk audit`.

use super::github_check::{
    format_bypass_label_skip_markdown, format_missing_credentials_skip_markdown,
    publish_bypassed_github_check_if_enabled, publish_github_check_if_enabled,
    publish_skipped_github_check_if_enabled,
};
use super::guards::can_fast_forward_completed_audit;
use super::render::{
    AuditSummaryLinks, AuditWatermarks, render_audit_output, resolve_effective_format,
};
use super::stages::{AuditCascadeOutcome, AuditCascadeResult, AuditCascadeThresholds};
use super::{AuditArgs, AuditFormat};
use crate::caseload::{
    CanonAdjudication, Caseload, CaseloadDocket, CaseloadEvidence, CaseloadVerdict,
    CaseloadVetting, VerdictStatus,
};
use crate::cli::CliError;
use crate::cli::github_args::ResolvedFilingSource;
use crate::cli::provenance::StageDisposition;
use crate::github::{GithubBypassMatch, GithubCheckTarget, detect_github_bypass_label};
use crate::telemetry::{TelemetryEvent, TelemetrySession};
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

pub(super) struct AuditOutputContext<'a> {
    pub(super) env: &'a BTreeMap<String, String>,
    pub(super) stdout: &'a mut dyn Write,
    pub(super) github_target: Option<&'a GithubCheckTarget>,
    pub(super) report_url: Option<&'a str>,
    pub(super) telemetry_events: Option<Vec<TelemetryEvent>>,
}

pub(super) fn should_capture_audit_telemetry(
    args: &AuditArgs,
    env: &BTreeMap<String, String>,
    github_target: Option<&GithubCheckTarget>,
) -> bool {
    github_target.is_some()
        || ((resolve_effective_format(args, env) == AuditFormat::Github
            || args.github_check.publish_github_check)
            && env
                .get("GITHUB_STEP_SUMMARY")
                .map(|s| s.trim())
                .is_some_and(|s| !s.is_empty()))
}

pub(super) fn try_preflight_short_circuits(
    args: &AuditArgs,
    resolved_filing: &ResolvedFilingSource,
    bypass_label: Option<&str>,
    incoming: &mut Option<Caseload>,
    thresholds: AuditCascadeThresholds,
    output_ctx: &mut AuditOutputContext<'_>,
    telemetry: &TelemetrySession<'_>,
) -> Option<Result<Caseload, CliError>> {
    if can_fast_forward_completed_audit(args, &resolved_filing.intake, incoming.as_ref())
        && let Some(completed) = incoming.take()
    {
        telemetry.finish_pipeline();
        let wm = AuditWatermarks::pre_populated(thresholds, completed.vetting.is_some());
        return Some(finalize_verdict_and_exit_code(
            args, completed, &wm, output_ctx,
        ));
    }

    if let Some(bypass) = detect_github_bypass_label(
        bypass_label,
        resolved_filing.fetched_pr_labels.as_deref(),
        resolved_filing.fetched_pr_actor.as_deref(),
        output_ctx.env,
    ) {
        telemetry.finish_pipeline();
        return Some(finish_bypassed_github_label(
            args,
            incoming.take().unwrap_or_default(),
            &bypass,
            output_ctx,
        ));
    }

    None
}

pub(super) fn finalize_verdict_and_exit_code(
    args: &AuditArgs,
    caseload: Caseload,
    wm: &AuditWatermarks,
    output_ctx: &mut AuditOutputContext<'_>,
) -> Result<Caseload, CliError> {
    args.io.write_output_caseload(&caseload)?;
    render_audit_output(
        args,
        &caseload,
        wm,
        output_ctx.telemetry_events.as_deref(),
        AuditSummaryLinks {
            github_target: output_ctx.github_target,
            report_url: output_ctx.report_url,
        },
        output_ctx.env,
        output_ctx.stdout,
    )?;
    publish_github_check_if_enabled(
        args,
        &caseload,
        output_ctx.telemetry_events.as_deref(),
        output_ctx.github_target,
        output_ctx.report_url,
        output_ctx.env,
    )?;
    if caseload
        .verdict
        .as_ref()
        .is_some_and(|v| v.status == VerdictStatus::Fail)
    {
        return Err(CliError::silent(1));
    }
    Ok(caseload)
}

pub(super) fn finish_zero_candidate_audit(
    args: &AuditArgs,
    caseload_after_discover: Caseload,
    intake_disp: StageDisposition,
    total_workspace_canons: Option<usize>,
    thresholds: AuditCascadeThresholds,
    output_ctx: &mut AuditOutputContext<'_>,
) -> Result<Caseload, CliError> {
    let short_circuited = caseload_after_discover
        .with_docket(CaseloadDocket::default())
        .with_evidence(CaseloadEvidence::default())
        .with_verdict(CaseloadVerdict::default());
    args.io.write_output_caseload(&short_circuited)?;
    let wm = AuditWatermarks::zero_candidates(intake_disp, total_workspace_canons, thresholds);
    render_audit_output(
        args,
        &short_circuited,
        &wm,
        output_ctx.telemetry_events.as_deref(),
        AuditSummaryLinks {
            github_target: output_ctx.github_target,
            report_url: output_ctx.report_url,
        },
        output_ctx.env,
        output_ctx.stdout,
    )?;
    publish_github_check_if_enabled(
        args,
        &short_circuited,
        output_ctx.telemetry_events.as_deref(),
        output_ctx.github_target,
        output_ctx.report_url,
        output_ctx.env,
    )?;
    Ok(short_circuited)
}

pub(super) fn handle_validation_failure(
    args: &AuditArgs,
    caseload: &Caseload,
    intake_disp: StageDisposition,
    discover_disp: StageDisposition,
    total_workspace_canons: Option<usize>,
    thresholds: AuditCascadeThresholds,
    output_ctx: &mut AuditOutputContext<'_>,
) -> Result<Caseload, CliError> {
    args.io.write_output_caseload(caseload)?;
    let wm = AuditWatermarks::validation_failed(
        intake_disp,
        discover_disp,
        total_workspace_canons,
        thresholds,
    );
    if resolve_effective_format(args, output_ctx.env) != AuditFormat::Compact {
        render_audit_output(
            args,
            caseload,
            &wm,
            output_ctx.telemetry_events.as_deref(),
            AuditSummaryLinks {
                github_target: output_ctx.github_target,
                report_url: output_ctx.report_url,
            },
            output_ctx.env,
            output_ctx.stdout,
        )?;
    }
    publish_github_check_if_enabled(
        args,
        caseload,
        output_ctx.telemetry_events.as_deref(),
        output_ctx.github_target,
        output_ctx.report_url,
        output_ctx.env,
    )?;

    let total_errors: usize = caseload.validation.as_ref().map_or(1, |v| v.total_errors());
    Err(CliError::runtime(format!(
        "Candidate canon validation failed with {total_errors} error(s); aborting `audit` before model spend.\n  \
         Hint: Run `canon-clerk validate` to inspect and repair malformed candidate canons."
    )))
}

pub(super) fn finalize_cascade_result(
    args: &AuditArgs,
    result: AuditCascadeResult,
    branch_a: (StageDisposition, StageDisposition, StageDisposition),
    total_workspace_canons: Option<usize>,
    thresholds: AuditCascadeThresholds,
    output_ctx: &mut AuditOutputContext<'_>,
) -> Result<Caseload, CliError> {
    match result {
        AuditCascadeResult::SkippedMissingCredentials {
            caseload,
            missing_provider_slug,
        } => finish_skipped_missing_credentials(args, caseload, &missing_provider_slug, output_ctx),
        AuditCascadeResult::Completed(outcome) => {
            let (intake, discover, validate) = branch_a;
            let wm = AuditWatermarks {
                intake,
                discover,
                validate,
                configure: outcome.configure_disp,
                docket: outcome.docket_disp,
                admit: outcome.admit_disp,
                dismiss: outcome.dismiss_disp,
                vet: outcome.vet_disp,
                audit: outcome.audit_disp,
                total_workspace_canons,
                docket_threshold: thresholds.docket_threshold,
                admit_threshold: thresholds.admit_threshold,
                vet_threshold: thresholds.vet_threshold,
                audit_threshold: thresholds.audit_threshold,
            };
            finalize_verdict_and_exit_code(args, outcome.caseload, &wm, output_ctx)
        }
    }
}

pub(super) fn finish_skipped_missing_credentials(
    args: &AuditArgs,
    caseload: Caseload,
    missing_provider_slug: &str,
    output_ctx: &mut AuditOutputContext<'_>,
) -> Result<Caseload, CliError> {
    args.io.write_output_caseload(&caseload)?;

    match resolve_effective_format(args, output_ctx.env) {
        AuditFormat::Json => {
            let serialized = serde_json::to_string_pretty(&caseload).map_err(|err| {
                CliError::runtime(format!("Failed to serialize Caseload JSON: {err}"))
            })?;
            writeln!(output_ctx.stdout, "{serialized}")
                .map_err(|err| CliError::runtime(format!("Failed to write to stdout: {err}")))?;
        }
        AuditFormat::Compact => {}
        AuditFormat::Stylish | AuditFormat::Github => {
            writeln!(
                output_ctx.stdout,
                "Canon Clerk Audit: SKIPPED (provider API credentials for `{missing_provider_slug}` are unavailable; --on-missing-credentials skip)"
            )
            .map_err(|err| CliError::runtime(format!("Failed to write to stdout: {err}")))?;
        }
    }

    if let Some(summary_path) = output_ctx
        .env
        .get("GITHUB_STEP_SUMMARY")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        && let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(Path::new(summary_path))
    {
        let _ = file
            .write_all(format_missing_credentials_skip_markdown(missing_provider_slug).as_bytes());
    }

    publish_skipped_github_check_if_enabled(args, missing_provider_slug, output_ctx.github_target)?;
    Ok(caseload)
}

pub(super) fn finish_bypassed_github_label(
    args: &AuditArgs,
    caseload: Caseload,
    bypass: &GithubBypassMatch,
    output_ctx: &mut AuditOutputContext<'_>,
) -> Result<Caseload, CliError> {
    args.io.write_output_caseload(&caseload)?;

    match resolve_effective_format(args, output_ctx.env) {
        AuditFormat::Json => {
            let serialized = serde_json::to_string_pretty(&caseload).map_err(|err| {
                CliError::runtime(format!("Failed to serialize Caseload JSON: {err}"))
            })?;
            writeln!(output_ctx.stdout, "{serialized}")
                .map_err(|err| CliError::runtime(format!("Failed to write to stdout: {err}")))?;
        }
        AuditFormat::Compact => {}
        AuditFormat::Stylish | AuditFormat::Github => {
            let actor_clause = bypass
                .actor
                .as_deref()
                .map(|actor| format!(" by @{actor}"))
                .unwrap_or_default();
            writeln!(
                output_ctx.stdout,
                "Canon Clerk Audit: SKIPPED (bypassed via pull request label `{}`{actor_clause})",
                bypass.label
            )
            .map_err(|err| CliError::runtime(format!("Failed to write to stdout: {err}")))?;
        }
    }

    if let Some(summary_path) = output_ctx
        .env
        .get("GITHUB_STEP_SUMMARY")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        && let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(Path::new(summary_path))
    {
        let _ = file.write_all(format_bypass_label_skip_markdown(bypass).as_bytes());
    }

    publish_bypassed_github_check_if_enabled(args, bypass, output_ctx.github_target)?;
    Ok(caseload)
}

pub(super) fn fold_vetted_to_verdict(
    vetting: &CaseloadVetting,
    audit_threshold: f64,
) -> CaseloadVerdict {
    let adjudications: Vec<CanonAdjudication> = vetting
        .vetted_cases
        .iter()
        .filter_map(|canon_ref| {
            vetting.cases.get(canon_ref).map(|assessment| {
                let compliance_score = assessment.folded_compliance_score();
                CanonAdjudication {
                    canon_path: canon_ref.clone(),
                    compliance_summary: assessment.vetting_summary.clone(),
                    compliance_score,
                    status: VerdictStatus::from_score(compliance_score, audit_threshold),
                    remediation: None,
                    annotations: Vec::new(),
                }
            })
        })
        .collect();
    CaseloadVerdict::from_adjudications(adjudications).with_threshold(audit_threshold)
}

pub(super) fn try_pre_populated_short_circuit(
    caseload: &Caseload,
    docket_pre_populated: bool,
    evidence_pre_populated: bool,
    vetting_pre_populated: bool,
    audit_threshold: f64,
) -> Option<AuditCascadeOutcome> {
    if vetting_pre_populated
        && !caseload
            .dismissal
            .as_ref()
            .is_some_and(|dm| !dm.escalated_cases.is_empty())
        && let Some(vetting) = caseload.vetting.as_ref()
        && vetting.is_all_vetted()
    {
        let cfg_disp = if caseload.config.is_some() {
            StageDisposition::PrePopulated
        } else {
            StageDisposition::SkippedAllVetted
        };
        let doc_disp = if caseload.docket.is_some() {
            StageDisposition::PrePopulated
        } else {
            StageDisposition::SkippedAllVetted
        };
        let adm_disp = if caseload.evidence.is_some() {
            StageDisposition::PrePopulated
        } else {
            StageDisposition::SkippedAllVetted
        };
        let dis_disp = if caseload.dismissal.is_some() {
            StageDisposition::PrePopulated
        } else {
            StageDisposition::SkippedAllVetted
        };
        return Some(AuditCascadeOutcome {
            caseload: caseload
                .clone()
                .with_verdict(fold_vetted_to_verdict(vetting, audit_threshold)),
            configure_disp: cfg_disp,
            docket_disp: doc_disp,
            admit_disp: adm_disp,
            dismiss_disp: dis_disp,
            vet_disp: StageDisposition::PrePopulated,
            audit_disp: StageDisposition::SkippedAllVetted,
        });
    }

    if evidence_pre_populated
        && caseload
            .evidence
            .as_ref()
            .is_some_and(|ev| ev.active_cases.is_empty())
    {
        let cfg_disp = if caseload.config.is_some() {
            StageDisposition::PrePopulated
        } else {
            StageDisposition::SkippedZeroEvidence
        };
        let doc_disp = if caseload.docket.is_some() {
            StageDisposition::PrePopulated
        } else {
            StageDisposition::SkippedZeroEvidence
        };
        return Some(AuditCascadeOutcome {
            caseload: caseload.clone().with_verdict(CaseloadVerdict::default()),
            configure_disp: cfg_disp,
            docket_disp: doc_disp,
            admit_disp: StageDisposition::PrePopulated,
            dismiss_disp: StageDisposition::SkippedZeroEvidence,
            vet_disp: StageDisposition::SkippedZeroEvidence,
            audit_disp: StageDisposition::SkippedZeroEvidence,
        });
    }

    if !evidence_pre_populated
        && docket_pre_populated
        && caseload
            .docket
            .as_ref()
            .is_some_and(|d| d.active_docket.is_empty())
    {
        let cfg_disp = if caseload.config.is_some() {
            StageDisposition::PrePopulated
        } else {
            StageDisposition::SkippedEmptyDocket
        };
        return Some(AuditCascadeOutcome {
            caseload: caseload
                .clone()
                .with_evidence(CaseloadEvidence::default())
                .with_verdict(CaseloadVerdict::default()),
            configure_disp: cfg_disp,
            docket_disp: StageDisposition::PrePopulated,
            admit_disp: StageDisposition::SkippedEmptyDocket,
            dismiss_disp: StageDisposition::SkippedEmptyDocket,
            vet_disp: StageDisposition::SkippedEmptyDocket,
            audit_disp: StageDisposition::SkippedEmptyDocket,
        });
    }

    None
}
