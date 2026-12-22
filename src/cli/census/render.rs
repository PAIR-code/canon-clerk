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

//! Stylish, compact (non-TTY plain-text default), and JSON output renderers for `canon-clerk census`.

use super::{CensusArgs, CensusFormat};
use crate::caseload::{Caseload, CaseloadCensus};
use crate::cli::CliError;
use crate::cli::provenance::{StageDisposition, fast_forward_suffix, format_thousands, glyph_for};
use std::collections::BTreeMap;
use std::io::Write;

/// Resolves the effective output format following `--json` > `--format` > TTY/env auto-detection.
///
/// In non-interactive environments (`!stdout_is_tty`, `CI`, or `NO_COLOR`), defaults to unadorned
/// delimiter-separated plain text (`CensusFormat::Compact`) unless an explicit `--format` or `--json`
/// flag was supplied.
pub(super) fn resolve_effective_format(
    args: &CensusArgs,
    env: &BTreeMap<String, String>,
    stdout_is_tty: bool,
) -> CensusFormat {
    if args.io.json {
        return CensusFormat::Json;
    }
    if let Some(explicit) = args.format {
        return explicit;
    }
    if stdout_is_tty && !is_non_interactive_env(env) {
        CensusFormat::Stylish
    } else {
        CensusFormat::Compact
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

pub(super) fn render_census_output(
    format: CensusFormat,
    caseload: &Caseload,
    census: &CaseloadCensus,
    disp: StageDisposition,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    match format {
        CensusFormat::Json => {
            let serialized = serde_json::to_string_pretty(caseload).map_err(|err| {
                CliError::runtime(format!("Failed to serialize Caseload JSON: {err}"))
            })?;
            writeln!(stdout, "{serialized}")
                .map_err(|err| CliError::runtime(format!("Failed to write to stdout: {err}")))?;
        }
        CensusFormat::Compact => {
            render_compact(census, stdout)
                .map_err(|err| CliError::runtime(format!("Failed to write to stdout: {err}")))?;
        }
        CensusFormat::Stylish => {
            render_stylish(census, disp, stdout)
                .map_err(|err| CliError::runtime(format!("Failed to write to stdout: {err}")))?;
        }
    }
    Ok(())
}

pub(super) fn emit_inaccessible_warnings(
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

fn render_compact(census: &CaseloadCensus, stdout: &mut dyn Write) -> std::io::Result<()> {
    for entry in &census.entries {
        let file_types = entry.file_types.join(",");
        writeln!(
            stdout,
            "entry\t{}\t{}\t{}\t{}\t{}",
            entry.path, entry.bytes, entry.estimated_tokens, entry.content_class, file_types
        )?;
    }
    for skipped in &census.inaccessible_entries {
        writeln!(
            stdout,
            "inaccessible\t{}\t{}\t{}",
            skipped.path, skipped.entry_kind, skipped.reason
        )?;
    }
    Ok(())
}

fn render_stylish(
    census: &CaseloadCensus,
    disp: StageDisposition,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    writeln!(stdout, "Pipeline Provenance:")?;
    write_census_provenance(census, disp, stdout)?;
    writeln!(stdout)?;

    let depth_label = census
        .max_depth_limit
        .map_or_else(|| "unbounded".to_string(), format_thousands);
    writeln!(
        stdout,
        "Repository Census (max files: {}, max depth: {depth_label}):",
        format_thousands(census.max_files_limit)
    )?;

    if !census.file_type_files.is_empty() {
        writeln!(
            stdout,
            "  File-Type Catalogs: {}",
            census.file_type_files.join(", ")
        )?;
    }
    if census.fallback_prune_applied {
        writeln!(stdout, "  Fallback Prune    : active (no root .gitignore)")?;
    }
    if census.truncated {
        writeln!(
            stdout,
            "  Truncated         : yes (reached --census-max-files {})",
            format_thousands(census.max_files_limit)
        )?;
    }

    if census.directory_rollups.is_empty() {
        writeln!(stdout, "  Directory Rollups : (none)")?;
    } else {
        writeln!(
            stdout,
            "  Directory Rollups ({} dirs, {} files, {} est. tokens):",
            census.directory_rollups.len(),
            format_thousands(census.total_files),
            format_thousands_u64(census.total_estimated_tokens)
        )?;
        for rollup in &census.directory_rollups {
            writeln!(
                stdout,
                "    - {} ({} files, {} bytes, {} est. tokens)",
                rollup.directory,
                format_thousands(rollup.file_count),
                format_thousands_u64(rollup.total_bytes),
                format_thousands_u64(rollup.estimated_tokens)
            )?;
        }
    }

    if !census.inaccessible_entries.is_empty() {
        writeln!(
            stdout,
            "  Inaccessible ({}):",
            census.inaccessible_entries.len()
        )?;
        for skipped in &census.inaccessible_entries {
            writeln!(
                stdout,
                "    - {} ({}, {})",
                skipped.path, skipped.entry_kind, skipped.reason
            )?;
        }
    }

    Ok(())
}

fn write_census_provenance(
    census: &CaseloadCensus,
    disp: StageDisposition,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    let suffix = fast_forward_suffix(disp);
    if census.total_files == 0 && disp == StageDisposition::Executed {
        return writeln!(stdout, "  ⊘ census    : 0 files inventoried");
    }
    let glyph = glyph_for(disp);
    if census.truncated {
        return writeln!(
            stdout,
            "  {glyph} census    : {} files (truncated at --census-max-files {}){suffix}",
            format_thousands(census.total_files),
            format_thousands(census.max_files_limit)
        );
    }
    writeln!(
        stdout,
        "  {glyph} census    : {} files ({} est. tokens across {} top-level dirs){suffix}",
        format_thousands(census.total_files),
        format_thousands_u64(census.total_estimated_tokens),
        format_thousands(census.directory_rollups.len())
    )
}

fn format_thousands_u64(n: u64) -> String {
    let raw = n.to_string();
    let len = raw.len();
    let mut out = String::with_capacity(len + len / 3);
    for (idx, ch) in raw.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}
