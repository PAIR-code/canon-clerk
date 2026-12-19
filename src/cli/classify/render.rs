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

//! Terminal output formatters (`stylish`, `compact`, `json`) for `canon-clerk classify`.

use super::ClassifyFormat;
use crate::caseload::{Caseload, CaseloadClassification};
use crate::cli::CliError;
use crate::cli::io::write_caseload_file;
use std::io::Write;
use std::path::Path;

pub(super) fn render_classify_output<W: Write + ?Sized>(
    caseload: &Caseload,
    format: ClassifyFormat,
    output_caseload: Option<&Path>,
    writer: &mut W,
) -> Result<(), CliError> {
    if let Some(path) = output_caseload {
        write_caseload_file(path, caseload)?;
    }

    match format {
        ClassifyFormat::Json => {
            let encoded = serde_json::to_string_pretty(caseload)
                .map_err(|err| CliError::runtime(format!("Failed to serialize Caseload: {err}")))?;
            writeln!(writer, "{encoded}")
                .map_err(|err| CliError::runtime(format!("Failed to write output: {err}")))?;
        }
        ClassifyFormat::Compact => {
            if let Some(classification) = &caseload.classification {
                render_compact(classification, writer)?;
            }
        }
        ClassifyFormat::Stylish => {
            render_stylish(caseload, writer)?;
        }
    }
    Ok(())
}

fn render_compact<W: Write + ?Sized>(
    classification: &CaseloadClassification,
    writer: &mut W,
) -> Result<(), CliError> {
    for (exhibit, scores) in &classification.scores {
        for (slug, score) in scores {
            let status = if *score >= classification.threshold {
                "matched"
            } else {
                "unmatched"
            };
            writeln!(writer, "{exhibit}\t{slug}\t{status}\t{score:.4}")
                .map_err(|err| CliError::runtime(format!("Failed to write output: {err}")))?;
        }
    }
    Ok(())
}

fn render_stylish<W: Write + ?Sized>(caseload: &Caseload, writer: &mut W) -> Result<(), CliError> {
    let Some(classification) = &caseload.classification else {
        writeln!(
            writer,
            "Semantic Classification: skipped (0 exhibits requiring semantic classification)"
        )
        .map_err(|err| CliError::runtime(format!("Failed to write output: {err}")))?;
        return Ok(());
    };

    writeln!(
        writer,
        "Semantic Classification ({} exhibit(s), threshold {:.2}):",
        classification.scores.len(),
        classification.threshold
    )
    .map_err(|err| CliError::runtime(format!("Failed to write output: {err}")))?;

    for (exhibit, scores) in &classification.scores {
        let mut matched: Vec<String> = Vec::new();
        let mut all_parts: Vec<String> = Vec::new();
        for (slug, score) in scores {
            all_parts.push(format!("{slug}={score:.2}"));
            if *score >= classification.threshold {
                matched.push(format!("{slug} ({score:.2})"));
            }
        }
        let summary = if matched.is_empty() {
            "(none matched)".to_string()
        } else {
            matched.join(", ")
        };
        writeln!(writer, "  {exhibit}: {summary}")
            .map_err(|err| CliError::runtime(format!("Failed to write output: {err}")))?;
        writeln!(writer, "    scores: {}", all_parts.join(", "))
            .map_err(|err| CliError::runtime(format!("Failed to write output: {err}")))?;
    }

    if let Some(canons) = &classification.candidate_canons {
        writeln!(
            writer,
            "\nPipeline Resolution: {} candidate canon(s) surviving",
            canons.len()
        )
        .map_err(|err| CliError::runtime(format!("Failed to write output: {err}")))?;
    }

    Ok(())
}
