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

//! Stylish, compact (non-TTY plain-text default), and JSON output renderers for `canon-clerk sample`.

use super::{SampleArgs, SampleFormat};
use crate::caseload::{Caseload, CaseloadCensus, CaseloadSample, SampleSkipReason};
use crate::cli::CliError;
use crate::cli::provenance::{
    StageDisposition, fast_forward_suffix, format_thousands, format_thousands_u64, glyph_for,
};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Write};

/// Resolves the effective output format following `--json` > `--format` > TTY/env auto-detection.
pub(super) fn resolve_effective_format(
    args: &SampleArgs,
    env: &BTreeMap<String, String>,
    stdout_is_tty: bool,
) -> SampleFormat {
    if args.io.json {
        return SampleFormat::Json;
    }
    if let Some(explicit) = args.format {
        return explicit;
    }
    if stdout_is_tty && !is_non_interactive_env(env) {
        SampleFormat::Stylish
    } else {
        SampleFormat::Compact
    }
}

fn is_non_interactive_env(env: &BTreeMap<String, String>) -> bool {
    let ci_active = env
        .get("CI")
        .map(String::as_str)
        .is_some_and(|v| !v.trim().is_empty() && !v.eq_ignore_ascii_case("false") && v != "0");
    let no_color_active = env
        .get("NO_COLOR")
        .map(String::as_str)
        .is_some_and(|v| !v.trim().is_empty());
    ci_active || no_color_active
}

pub(super) fn render_sample_output(
    format: SampleFormat,
    caseload: &Caseload,
    sample: &CaseloadSample,
    census_disp: Option<StageDisposition>,
    sample_disp: StageDisposition,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let write_result = match format {
        SampleFormat::Json => {
            let serialized = serde_json::to_string_pretty(caseload).map_err(|err| {
                CliError::runtime(format!("Failed to serialize Caseload JSON: {err}"))
            })?;
            writeln!(stdout, "{serialized}")
        }
        SampleFormat::Compact => render_compact(sample, stdout),
        SampleFormat::Stylish => render_stylish(
            caseload.census.as_ref(),
            sample,
            census_disp,
            sample_disp,
            stdout,
        ),
    };
    map_stdout_write_result(write_result)
}

fn map_stdout_write_result(result: std::io::Result<()>) -> Result<(), CliError> {
    match result {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::BrokenPipe => Ok(()),
        Err(err) => Err(CliError::runtime(format!(
            "Failed to write to stdout: {err}"
        ))),
    }
}

pub(super) fn emit_census_inaccessible_warnings(
    census: &CaseloadCensus,
    stderr: &mut dyn Write,
) -> Result<(), CliError> {
    for entry in &census.inaccessible_entries {
        writeln!(
            stderr,
            "warning: census skipped inaccessible {} `{}` ({})",
            entry.entry_kind, entry.path, entry.reason
        )
        .map_err(|err| CliError::runtime(format!("Failed to write to stderr: {err}")))?;
    }
    Ok(())
}

pub(super) fn emit_sample_skip_warnings(
    sample: &CaseloadSample,
    stderr: &mut dyn Write,
) -> Result<(), CliError> {
    for skipped in &sample.skipped_entries {
        if skipped.reason != SampleSkipReason::Oversized {
            writeln!(
                stderr,
                "warning: sample skipped `{}` ({})",
                skipped.path, skipped.reason
            )
            .map_err(|err| CliError::runtime(format!("Failed to write to stderr: {err}")))?;
        }
    }
    Ok(())
}

fn render_compact(sample: &CaseloadSample, stdout: &mut dyn Write) -> std::io::Result<()> {
    writeln!(
        stdout,
        "summary\t{}\t{}\t{}\t{}/{}\t{}/{}\t{}\t{}\t{}\t{}",
        sample.strategy,
        sample.seed,
        sample.stop_reason,
        sample.sampled_files,
        sample.eligible_text_files,
        sample.sampled_chars,
        sample.max_total_chars_limit,
        sample.max_file_chars_limit,
        sample.sampled_estimated_tokens,
        sample.excluded_binary_files,
        sample.census_truncated
    )?;
    for cov in &sample.directory_coverage {
        writeln!(
            stdout,
            "coverage\t{}\t{}\t{}\t{}\t{}",
            cov.directory,
            cov.sampled_files,
            cov.eligible_text_files,
            cov.sampled_chars,
            cov.sampled_estimated_tokens
        )?;
    }
    for entry in &sample.entries {
        let file_types = entry.file_types.join(",");
        writeln!(
            stdout,
            "entry\t{}\t{}\t{}\t{}\t{}\t{:.6}\t{}",
            entry.path,
            entry.rank,
            entry.bytes,
            entry.chars,
            entry.estimated_tokens,
            entry.weight,
            file_types
        )?;
    }
    for skipped in &sample.skipped_entries {
        writeln!(stdout, "skipped\t{}\t{}", skipped.path, skipped.reason)?;
    }
    Ok(())
}

fn render_stylish(
    census: Option<&CaseloadCensus>,
    sample: &CaseloadSample,
    census_disp: Option<StageDisposition>,
    sample_disp: StageDisposition,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    writeln!(stdout, "Pipeline Provenance:")?;
    if let (Some(census_data), Some(disp)) = (census, census_disp) {
        write_census_watermark(census_data, disp, stdout)?;
    }
    write_sample_watermark(sample, sample_disp, stdout)?;
    writeln!(stdout)?;

    writeln!(
        stdout,
        "Repository Sample (strategy: {}, seed: {}, max files: {}, max file chars: {}, max chars: {}, stop: {}):",
        sample.strategy,
        sample.seed,
        format_thousands(sample.max_files_limit),
        format_thousands(sample.max_file_chars_limit),
        format_thousands(sample.max_total_chars_limit),
        sample.stop_reason
    )?;
    writeln!(
        stdout,
        "  Selected          : {}/{} text files ({} chars, {} est. tokens)",
        format_thousands(sample.sampled_files),
        format_thousands(sample.eligible_text_files),
        format_thousands(sample.sampled_chars),
        format_thousands_u64(sample.sampled_estimated_tokens)
    )?;
    if sample.excluded_binary_files > 0 {
        writeln!(
            stdout,
            "  Excluded Binary   : {} files",
            format_thousands(sample.excluded_binary_files)
        )?;
    }
    if sample.census_truncated {
        writeln!(stdout, "  Census Truncated  : yes")?;
    }

    if !sample.directory_coverage.is_empty() {
        writeln!(
            stdout,
            "  Directory Coverage ({} dirs):",
            format_thousands(sample.directory_coverage.len())
        )?;
        for cov in &sample.directory_coverage {
            writeln!(
                stdout,
                "    - {:<20} {}/{} files ({} chars, {} est. tokens)",
                cov.directory,
                format_thousands(cov.sampled_files),
                format_thousands(cov.eligible_text_files),
                format_thousands(cov.sampled_chars),
                format_thousands_u64(cov.sampled_estimated_tokens)
            )?;
        }
    }

    if !sample.entries.is_empty() {
        writeln!(
            stdout,
            "  Selected Entries ({}):",
            format_thousands(sample.entries.len())
        )?;
        for entry in &sample.entries {
            writeln!(
                stdout,
                "    - #{:<3} {} ({} chars, {} est. tokens)",
                entry.rank,
                entry.path,
                format_thousands(entry.chars),
                format_thousands_u64(entry.estimated_tokens)
            )?;
        }
    }

    if !sample.skipped_entries.is_empty() {
        writeln!(
            stdout,
            "  Skipped ({}):",
            format_thousands(sample.skipped_entries.len())
        )?;
        for skipped in &sample.skipped_entries {
            writeln!(stdout, "    - {} ({})", skipped.path, skipped.reason)?;
        }
    }

    Ok(())
}

fn write_census_watermark(
    census: &CaseloadCensus,
    disp: StageDisposition,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    let empty = census.total_files == 0;
    let glyph = if empty && disp == StageDisposition::Executed {
        "⊘"
    } else {
        glyph_for(disp)
    };
    let suffix = fast_forward_suffix(disp);
    if empty {
        writeln!(stdout, "  {glyph} census    : 0 files inventoried{suffix}")
    } else {
        writeln!(
            stdout,
            "  {glyph} census    : {} text files ({} est. tokens){suffix}",
            format_thousands(census.text_files),
            format_thousands_u64(census.estimated_text_tokens)
        )
    }
}

fn write_sample_watermark(
    sample: &CaseloadSample,
    disp: StageDisposition,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    let empty = sample.sampled_files == 0;
    let glyph = if empty && disp == StageDisposition::Executed {
        "⊘"
    } else {
        glyph_for(disp)
    };
    let suffix = fast_forward_suffix(disp);
    if empty {
        writeln!(
            stdout,
            "  {glyph} sample    : 0/{} text files sampled{suffix}",
            format_thousands(sample.eligible_text_files)
        )
    } else if disp == StageDisposition::PrePopulated {
        writeln!(
            stdout,
            "  {glyph} sample    : {}/{} text files ({} chars, {} est. tokens, fast-forward: pre-populated)",
            format_thousands(sample.sampled_files),
            format_thousands(sample.eligible_text_files),
            format_thousands(sample.sampled_chars),
            format_thousands_u64(sample.sampled_estimated_tokens)
        )
    } else {
        writeln!(
            stdout,
            "  {glyph} sample    : {}/{} text files ({} chars, {} est. tokens, stop: {})",
            format_thousands(sample.sampled_files),
            format_thousands(sample.eligible_text_files),
            format_thousands(sample.sampled_chars),
            format_thousands_u64(sample.sampled_estimated_tokens),
            sample.stop_reason
        )
    }
}
