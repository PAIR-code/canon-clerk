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

//! Terminal Funnel Provenance receipt and `stylish`/`compact`/`json` output formatters for `canon-clerk classify`.

use super::{ClassifyArgs, ClassifyFormat};
use crate::caseload::{Caseload, CaseloadClassification, HeuristicNode};
use crate::cli::CliError;
use crate::cli::provenance::{
    StageDisposition, write_classify_provenance, write_closure_configure_provenance,
    write_intent_intake_provenance, write_survey_provenance,
};
use std::io::Write;

/// Complete provenance watermarks across the `[intake, survey, configure, classify]` closure.
#[derive(Debug, Clone, Copy)]
pub(super) struct ClassifyWatermarks {
    pub intake: StageDisposition,
    pub survey: StageDisposition,
    pub configure: StageDisposition,
    pub classify: StageDisposition,
    pub threshold: f64,
}

pub(super) fn render_classify_output(
    args: &ClassifyArgs,
    caseload: &Caseload,
    watermarks: &ClassifyWatermarks,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let effective_format = if args.io.json {
        ClassifyFormat::Json
    } else {
        args.format
    };

    match effective_format {
        ClassifyFormat::Json => {
            let serialized = serde_json::to_string_pretty(caseload).map_err(|err| {
                CliError::runtime(format!("Failed to serialize Caseload JSON: {err}"))
            })?;
            writeln!(stdout, "{serialized}")
                .map_err(|err| CliError::runtime(format!("Failed to write to stdout: {err}")))?;
        }
        ClassifyFormat::Compact => {
            if let Some(cls) = &caseload.classification {
                render_compact_output(cls, stdout).map_err(|err| {
                    CliError::runtime(format!("Failed to write compact output: {err}"))
                })?;
            }
        }
        ClassifyFormat::Stylish => {
            render_stylish_output(caseload, watermarks, stdout).map_err(|err| {
                CliError::runtime(format!("Failed to write stylish output: {err}"))
            })?;
        }
    }

    Ok(())
}

fn render_compact_output(
    cls: &CaseloadClassification,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    writeln!(stdout, "outcome\t{}", cls.outcome.as_str())?;
    writeln!(stdout, "kind\t{}", cls.kind.as_str())?;
    writeln!(stdout, "survey_grounded\t{}", cls.survey_grounded)?;
    writeln!(stdout, "good_faith\t{:.2}", cls.scores.good_faith)?;
    if let Some(in_scope) = cls.scores.in_scope {
        writeln!(stdout, "in_scope\t{in_scope:.2}")?;
    }
    writeln!(stdout, "actionable\t{:.2}", cls.scores.actionable)?;
    writeln!(stdout, "bug_report\t{:.2}", cls.scores.bug_report)?;
    writeln!(stdout, "change_proposal\t{:.2}", cls.scores.change_proposal)?;
    writeln!(stdout, "question\t{:.2}", cls.scores.question)?;
    Ok(())
}

fn render_stylish_output(
    caseload: &Caseload,
    wm: &ClassifyWatermarks,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    writeln!(stdout, "Pipeline Provenance:")?;
    write_intent_intake_provenance(caseload.intake.as_ref(), wm.intake, stdout)?;
    write_survey_provenance(caseload.survey.as_ref(), wm.survey, stdout)?;
    write_closure_configure_provenance(caseload, &[HeuristicNode::Classify], wm.configure, stdout)?;
    write_classify_provenance(
        caseload.classification.as_ref(),
        wm.classify,
        wm.threshold,
        stdout,
    )?;
    writeln!(stdout)?;

    if let Some(cls) = &caseload.classification {
        writeln!(stdout, "Inquiry Classification:")?;
        writeln!(stdout, "  Outcome        : {}", cls.outcome.as_str())?;
        writeln!(stdout, "  Kind           : {}", cls.kind.as_str())?;
        writeln!(
            stdout,
            "  Survey Grounded: {}",
            if cls.survey_grounded { "yes" } else { "no" }
        )?;
        writeln!(stdout, "  Threshold      : {:.2}", wm.threshold)?;
        writeln!(stdout, "  Scores:")?;
        writeln!(stdout, "    good_faith     : {:.2}", cls.scores.good_faith)?;
        if let Some(in_scope) = cls.scores.in_scope {
            writeln!(stdout, "    in_scope       : {in_scope:.2}")?;
        }
        writeln!(stdout, "    actionable     : {:.2}", cls.scores.actionable)?;
        writeln!(stdout, "    bug_report     : {:.2}", cls.scores.bug_report)?;
        writeln!(
            stdout,
            "    change_proposal: {:.2}",
            cls.scores.change_proposal
        )?;
        writeln!(stdout, "    question       : {:.2}", cls.scores.question)?;
    }

    Ok(())
}
