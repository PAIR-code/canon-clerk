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

//! Pipeline Funnel Provenance receipt helpers for `survey` and `classify` stages.

use crate::caseload::{CaseloadClassification, CaseloadSurvey, ClassificationOutcome};
use crate::cli::provenance::{StageDisposition, fast_forward_suffix, format_thousands, glyph_for};
use std::io::Write;

/// Writes the `survey` provenance line for Branch C (`survey`) closures (`docs/architecture/nodes/survey.md` §5).
pub(crate) fn write_survey_provenance(
    survey: Option<&CaseloadSurvey>,
    disp: StageDisposition,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    match disp {
        StageDisposition::SkippedZeroCandidates => {
            return writeln!(
                stdout,
                "  ⊘ survey    : (fast-forward: zero candidate canons)"
            );
        }
        StageDisposition::SkippedValidationFailed => {
            return writeln!(
                stdout,
                "  ⊘ survey    : (fast-forward: canon validation failed)"
            );
        }
        _ => {}
    }
    let suffix = fast_forward_suffix(disp);
    let (file_count, total_chars) = survey.map_or((0, 0), |s| (s.files.len(), s.total_chars));
    if file_count == 0 && disp == StageDisposition::Executed {
        return writeln!(stdout, "  ⊘ survey    : 0 context files matched");
    }
    let glyph = glyph_for(disp);
    let noun = if file_count == 1 { "file" } else { "files" };
    writeln!(
        stdout,
        "  {glyph} survey    : {file_count} context {noun} ({} chars){suffix}",
        format_thousands(total_chars)
    )
}

/// Writes the `classify` provenance line for `classify` and `apprise` closures (`docs/architecture/nodes/classify.md` §5).
pub(crate) fn write_classify_provenance(
    classification: Option<&CaseloadClassification>,
    disp: StageDisposition,
    threshold: f64,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    match disp {
        StageDisposition::SkippedZeroCandidates => {
            return writeln!(
                stdout,
                "  ⊘ classify  : (fast-forward: zero candidate canons)"
            );
        }
        StageDisposition::SkippedValidationFailed => {
            return writeln!(
                stdout,
                "  ⊘ classify  : (fast-forward: canon validation failed)"
            );
        }
        _ => {}
    }
    let glyph = glyph_for(disp);
    let suffix = fast_forward_suffix(disp);
    let Some(cls) = classification else {
        return writeln!(stdout, "  {glyph} classify  : (not populated){suffix}");
    };
    if disp == StageDisposition::PrePopulated {
        return writeln!(
            stdout,
            "  {glyph} classify  : {} ({}){suffix}",
            cls.outcome.as_str(),
            cls.kind.as_str()
        );
    }
    if cls.outcome == ClassificationOutcome::Adversarial {
        return writeln!(
            stdout,
            "  {glyph} classify  : adversarial ({}; good_faith {:.2} < {threshold:.2})",
            cls.kind.as_str(),
            cls.scores.good_faith
        );
    }
    let scope_part = match cls.scores.in_scope {
        Some(v) => format!(", in_scope {v:.2}"),
        None => String::new(),
    };
    writeln!(
        stdout,
        "  {glyph} classify  : {} ({}; good_faith {:.2}{scope_part}, actionable {:.2}; threshold {threshold:.2})",
        cls.outcome.as_str(),
        cls.kind.as_str(),
        cls.scores.good_faith,
        cls.scores.actionable
    )
}
