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

//! Terminal Funnel Provenance receipt and `stylish`/`markdown`/`json` renderers for `canon-clerk advise`
//! (`docs/architecture/nodes/advise.md` §5).

use super::{AdviseArgs, AdviseFormat};
use crate::caseload::{Caseload, CaseloadAdvisory, CaseloadApprisal, HeuristicNode};
use crate::cli::CliError;
use crate::cli::apprise::render::{AppriseThresholds, write_apprise_provenance};
use crate::cli::provenance::{
    StageDisposition, write_advise_provenance, write_closure_configure_provenance,
    write_discover_provenance, write_intent_intake_provenance, write_screen_provenance,
    write_survey_provenance, write_validate_provenance,
};
use std::io::Write;

/// Complete provenance watermarks across `[intake, discover, validate, survey, configure, screen, apprise, advise]`.
#[derive(Debug, Clone, Copy)]
pub(super) struct AdviseWatermarks {
    pub intake: StageDisposition,
    pub discover: StageDisposition,
    pub validate: StageDisposition,
    pub survey: StageDisposition,
    pub configure: StageDisposition,
    pub screen: StageDisposition,
    pub apprise: StageDisposition,
    pub advise: StageDisposition,
    pub total_workspace_canons: Option<usize>,
    pub thresholds: AppriseThresholds,
}

pub(super) fn pre_populated_watermarks(thresholds: AppriseThresholds) -> AdviseWatermarks {
    AdviseWatermarks {
        intake: StageDisposition::PrePopulated,
        discover: StageDisposition::PrePopulated,
        validate: StageDisposition::PrePopulated,
        survey: StageDisposition::PrePopulated,
        configure: StageDisposition::PrePopulated,
        screen: StageDisposition::PrePopulated,
        apprise: StageDisposition::PrePopulated,
        advise: StageDisposition::PrePopulated,
        total_workspace_canons: None,
        thresholds,
    }
}

pub(super) fn render_advise_output(
    args: &AdviseArgs,
    caseload: &Caseload,
    watermarks: &AdviseWatermarks,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let effective_format = if args.io.json {
        AdviseFormat::Json
    } else {
        args.format
    };

    match effective_format {
        AdviseFormat::Json => {
            let serialized = serde_json::to_string_pretty(caseload).map_err(|err| {
                CliError::runtime(format!("Failed to serialize Caseload JSON: {err}"))
            })?;
            writeln!(stdout, "{serialized}")
                .map_err(|err| CliError::runtime(format!("Failed to write to stdout: {err}")))?;
        }
        AdviseFormat::Markdown => {
            render_markdown_output(caseload, stdout).map_err(|err| {
                CliError::runtime(format!("Failed to write markdown output: {err}"))
            })?;
        }
        AdviseFormat::Stylish => {
            render_stylish_output(caseload, watermarks, stdout).map_err(|err| {
                CliError::runtime(format!("Failed to write stylish output: {err}"))
            })?;
        }
    }

    Ok(())
}

fn render_stylish_output(
    caseload: &Caseload,
    wm: &AdviseWatermarks,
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
        &[
            HeuristicNode::Screen,
            HeuristicNode::Apprise,
            HeuristicNode::Advise,
        ],
        wm.configure,
        stdout,
    )?;
    write_screen_provenance(
        caseload.screening.as_ref(),
        wm.screen,
        wm.thresholds.screen,
        stdout,
    )?;
    write_apprise_provenance(
        caseload.apprisal.as_ref(),
        caseload.screening.as_ref(),
        wm.apprise,
        wm.thresholds.apprise,
        stdout,
    )?;
    write_advise_provenance(
        caseload.advisory.as_ref(),
        caseload.screening.as_ref(),
        wm.advise,
        stdout,
    )?;
    writeln!(stdout)?;

    if let Some(advisory) = caseload.advisory.as_ref() {
        write_stylish_advisory_brief(advisory, stdout)?;
    }

    Ok(())
}

fn write_stylish_advisory_brief(
    advisory: &CaseloadAdvisory,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    let kind_suffix = advisory
        .inquiry_kind
        .map(|k| format!(" [{}]", k.as_str()))
        .unwrap_or_default();
    writeln!(stdout, "Advisory Opinion{kind_suffix}:")?;
    writeln!(stdout, "  {}", advisory.summary)?;

    if advisory.is_empty_applicable() {
        return Ok(());
    }

    if !advisory.risks.is_empty() {
        writeln!(stdout, "\nDirect Risks / Conflicts:")?;
        for risk in &advisory.risks {
            writeln!(stdout, "  - {}: {}", risk.title, risk.detail)?;
            if !risk.canon_paths.is_empty() {
                writeln!(stdout, "    Canons: {}", risk.canon_paths.join(", "))?;
            }
        }
    }

    if !advisory.omissions.is_empty() {
        writeln!(stdout, "\nLatent Omissions / Required Artifacts:")?;
        for omission in &advisory.omissions {
            writeln!(stdout, "  - {}: {}", omission.title, omission.detail)?;
            if !omission.artifact_paths.is_empty() {
                writeln!(
                    stdout,
                    "    Artifacts: {}",
                    omission.artifact_paths.join(", ")
                )?;
            }
            if !omission.canon_paths.is_empty() {
                writeln!(stdout, "    Canons: {}", omission.canon_paths.join(", "))?;
            }
        }
    }

    if !advisory.guidance.is_empty() {
        writeln!(stdout, "\nGrouped Domain Guidance:")?;
        for group in &advisory.guidance {
            writeln!(stdout, "  [{}]", group.theme)?;
            for item in &group.directives {
                writeln!(stdout, "    - {}", item.guidance)?;
                if !item.canon_paths.is_empty() {
                    writeln!(stdout, "      Canons: {}", item.canon_paths.join(", "))?;
                }
            }
        }
    }

    writeln!(stdout, "\nProvenance:")?;
    writeln!(
        stdout,
        "  Applicable canons : {} ({} cited, {} baseline suppressed)",
        advisory.provenance.applicable_canons.len(),
        advisory.provenance.cited_canons.len(),
        advisory.suppressed_baseline_canons.len()
    )?;
    if !advisory.provenance.survey_files.is_empty() {
        writeln!(
            stdout,
            "  Survey files      : {}",
            advisory.provenance.survey_files.join(", ")
        )?;
    }
    if !advisory.provenance.grounded_references.is_empty() {
        writeln!(
            stdout,
            "  References        : {}",
            advisory.provenance.grounded_references.join(", ")
        )?;
    }
    if !advisory.provenance.omitted_references.is_empty() {
        writeln!(
            stdout,
            "  Omitted refs      : {}",
            advisory.provenance.omitted_references.join(", ")
        )?;
    }

    Ok(())
}

/// Emits pure, cold-read-ready GitHub Flavored Markdown with zero ANSI chrome.
pub(super) fn render_markdown_output(
    caseload: &Caseload,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    let Some(advisory) = caseload.advisory.as_ref() else {
        if let Some(scr) = caseload.screening.as_ref() {
            writeln!(stdout, "## Canon Clerk Advisory\n")?;
            writeln!(
                stdout,
                "Screening outcome: `{}` (`{}`). Advisory synthesis was skipped.",
                scr.outcome.as_str(),
                scr.kind.as_str()
            )?;
        }
        return Ok(());
    };

    let heading_suffix = advisory
        .inquiry_kind
        .map(|k| format!(" (`{}`)", k.as_str()))
        .unwrap_or_default();
    writeln!(stdout, "## Canon Clerk Advisory{heading_suffix}\n")?;
    writeln!(stdout, "{}\n", advisory.summary)?;

    if advisory.is_empty_applicable() {
        return Ok(());
    }

    write_markdown_risks_and_omissions(advisory, stdout)?;
    write_markdown_guidance(advisory, stdout)?;
    write_markdown_provenance(advisory, stdout)
}

fn write_markdown_risks_and_omissions(
    advisory: &CaseloadAdvisory,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    if !advisory.risks.is_empty() {
        writeln!(stdout, "### Direct Risks & Conflicts\n")?;
        for risk in &advisory.risks {
            let cites = format_code_list(&risk.canon_paths);
            if cites.is_empty() {
                writeln!(stdout, "- **{}:** {}", risk.title, risk.detail)?;
            } else {
                writeln!(stdout, "- **{}:** {} ({cites})", risk.title, risk.detail)?;
            }
        }
        writeln!(stdout)?;
    }

    if !advisory.omissions.is_empty() {
        writeln!(stdout, "### Latent Omissions & Required Artifacts\n")?;
        for omission in &advisory.omissions {
            let mut meta = Vec::new();
            if !omission.artifact_paths.is_empty() {
                meta.push(format!(
                    "files: {}",
                    format_code_list(&omission.artifact_paths)
                ));
            }
            if !omission.canon_paths.is_empty() {
                meta.push(format!(
                    "canons: {}",
                    format_code_list(&omission.canon_paths)
                ));
            }
            if meta.is_empty() {
                writeln!(stdout, "- **{}:** {}", omission.title, omission.detail)?;
            } else {
                writeln!(
                    stdout,
                    "- **{}:** {} ({})",
                    omission.title,
                    omission.detail,
                    meta.join("; ")
                )?;
            }
        }
        writeln!(stdout)?;
    }
    Ok(())
}

fn write_markdown_guidance(
    advisory: &CaseloadAdvisory,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    if advisory.guidance.is_empty() {
        return Ok(());
    }
    writeln!(stdout, "### Grouped Domain Guidance\n")?;
    for group in &advisory.guidance {
        writeln!(stdout, "#### {}\n", group.theme)?;
        for item in &group.directives {
            let cites = format_code_list(&item.canon_paths);
            if cites.is_empty() {
                writeln!(stdout, "- {}", item.guidance)?;
            } else {
                writeln!(stdout, "- {} ({cites})", item.guidance)?;
            }
        }
        writeln!(stdout)?;
    }
    Ok(())
}

fn write_markdown_provenance(
    advisory: &CaseloadAdvisory,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    writeln!(stdout, "<details>")?;
    writeln!(
        stdout,
        "<summary>Provenance ({}/{} canons cited, {} collapsed)</summary>\n",
        advisory.provenance.cited_canons.len(),
        advisory.provenance.applicable_canons.len(),
        advisory.suppressed_baseline_canons.len()
    )?;
    for (label, list) in [
        ("Surveyed repo context", &advisory.provenance.survey_files),
        (
            "Grounded `references:`",
            &advisory.provenance.grounded_references,
        ),
        (
            "Omitted `references:` (budget/unreadable)",
            &advisory.provenance.omitted_references,
        ),
        (
            "Collapsed baseline canons",
            &advisory.suppressed_baseline_canons,
        ),
    ] {
        if !list.is_empty() {
            writeln!(stdout, "- **{label}:** {}", format_code_list(list))?;
        }
    }
    writeln!(stdout, "\n</details>")?;
    Ok(())
}

fn format_code_list(items: &[String]) -> String {
    items
        .iter()
        .map(|item| format!("`{item}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal short-circuit helper threading CLI args, caseload, dispositions, thresholds, and stdout"
)]
pub(super) fn finish_zero_candidate_advisory(
    args: &AdviseArgs,
    caseload: Caseload,
    intake_disp: StageDisposition,
    total_workspace_canons: Option<usize>,
    thresholds: AppriseThresholds,
    stdout: &mut dyn Write,
) -> Result<Caseload, CliError> {
    let empty_apprisal = CaseloadApprisal::default().with_threshold(thresholds.apprise);
    let empty_advisory = CaseloadAdvisory::empty(None, Vec::new());
    let enriched = caseload
        .with_apprisal(empty_apprisal)
        .with_advisory(empty_advisory);
    args.io.write_output_caseload(&enriched)?;
    let wm = AdviseWatermarks {
        intake: intake_disp,
        discover: StageDisposition::ZeroCandidateShortCircuit,
        validate: StageDisposition::SkippedZeroCandidates,
        survey: StageDisposition::SkippedZeroCandidates,
        configure: StageDisposition::SkippedZeroCandidates,
        screen: StageDisposition::SkippedZeroCandidates,
        apprise: StageDisposition::SkippedZeroCandidates,
        advise: StageDisposition::SkippedZeroCandidates,
        total_workspace_canons,
        thresholds,
    };
    render_advise_output(args, &enriched, &wm, stdout)?;
    Ok(enriched)
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal validation-failure helper threading CLI args, caseload, dispositions, thresholds, and stdout"
)]
pub(super) fn handle_validation_failure(
    args: &AdviseArgs,
    caseload: &Caseload,
    intake_disp: StageDisposition,
    discover_disp: StageDisposition,
    total_workspace_canons: Option<usize>,
    thresholds: AppriseThresholds,
    stdout: &mut dyn Write,
) -> Result<Caseload, CliError> {
    args.io.write_output_caseload(caseload)?;
    let wm = AdviseWatermarks {
        intake: intake_disp,
        discover: discover_disp,
        validate: StageDisposition::ValidationFailed,
        survey: StageDisposition::SkippedValidationFailed,
        configure: StageDisposition::SkippedValidationFailed,
        screen: StageDisposition::SkippedValidationFailed,
        apprise: StageDisposition::SkippedValidationFailed,
        advise: StageDisposition::SkippedValidationFailed,
        total_workspace_canons,
        thresholds,
    };
    render_advise_output(args, caseload, &wm, stdout)?;
    Err(CliError::runtime(
        "Candidate canon validation failed; aborting `advise` before provider configuration.\n  \
         Hint: Run `canon-clerk validate --all-canons` to inspect and repair candidate canon syntax errors.",
    ))
}
