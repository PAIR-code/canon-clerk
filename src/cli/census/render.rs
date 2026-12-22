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
use crate::caseload::{Caseload, CaseloadCensus, CensusDirectoryRollup};
use crate::cli::CliError;
use crate::cli::provenance::{
    StageDisposition, fast_forward_suffix, format_thousands, format_thousands_u64, glyph_for,
};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Write};

const TOP_FILE_TYPE_TAGS_LIMIT: usize = 5;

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
    let write_result = match format {
        CensusFormat::Json => {
            let serialized = serde_json::to_string_pretty(caseload).map_err(|err| {
                CliError::runtime(format!("Failed to serialize Caseload JSON: {err}"))
            })?;
            writeln!(stdout, "{serialized}")
        }
        CensusFormat::Compact => render_compact(census, stdout),
        CensusFormat::Stylish => render_stylish(census, disp, stdout),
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

fn top_file_type_tags(counts: &BTreeMap<String, usize>) -> Vec<&str> {
    let mut pairs: Vec<(&str, usize)> = counts
        .iter()
        .map(|(slug, &count)| (slug.as_str(), count))
        .collect();
    pairs.sort_by(|(slug_a, count_a), (slug_b, count_b)| {
        count_b.cmp(count_a).then_with(|| slug_a.cmp(slug_b))
    });
    pairs
        .into_iter()
        .take(TOP_FILE_TYPE_TAGS_LIMIT)
        .map(|(slug, _)| slug)
        .collect()
}

fn pluralize(count: usize, singular: &'static str, plural: &'static str) -> &'static str {
    if count == 1 { singular } else { plural }
}

fn render_compact(census: &CaseloadCensus, stdout: &mut dyn Write) -> std::io::Result<()> {
    for rollup in &census.directory_rollups {
        let top_text = top_file_type_tags(&rollup.text_file_type_counts).join(",");
        let top_binary = top_file_type_tags(&rollup.binary_file_type_counts).join(",");
        writeln!(
            stdout,
            "rollup\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            rollup.directory,
            rollup.text_files,
            rollup.text_bytes,
            rollup.estimated_text_tokens,
            rollup.binary_files,
            rollup.binary_bytes,
            top_text,
            top_binary
        )?;
    }
    for entry in &census.entries {
        let file_types = entry.file_types.join(",");
        let tokens_col = entry
            .estimated_tokens
            .map_or_else(|| "-".to_string(), |tokens| tokens.to_string());
        writeln!(
            stdout,
            "entry\t{}\t{}\t{}\t{}\t{}",
            entry.path, entry.bytes, tokens_col, entry.content_class, file_types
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

    render_text_inventory_section(census, stdout)?;
    render_binary_assets_section(census, stdout)?;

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

fn render_text_inventory_section(
    census: &CaseloadCensus,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    let text_rollups: Vec<&CensusDirectoryRollup> = census
        .directory_rollups
        .iter()
        .filter(|rollup| rollup.text_files > 0)
        .collect();

    if text_rollups.is_empty() {
        writeln!(stdout, "  Text Inventory    : (none)")?;
        return Ok(());
    }

    writeln!(
        stdout,
        "  Text Inventory ({} {}, {} {}, {} bytes, {} est. tokens):",
        format_thousands(text_rollups.len()),
        pluralize(text_rollups.len(), "dir", "dirs"),
        format_thousands(census.text_files),
        pluralize(census.text_files, "file", "files"),
        format_thousands_u64(census.text_bytes),
        format_thousands_u64(census.estimated_text_tokens)
    )?;
    for rollup in text_rollups {
        let tags = top_file_type_tags(&rollup.text_file_type_counts);
        let tag_suffix = if tags.is_empty() {
            String::new()
        } else {
            format!(" · {}", tags.join(", "))
        };
        writeln!(
            stdout,
            "    - {} ({} {}, {} bytes, {} est. tokens{tag_suffix})",
            rollup.directory,
            format_thousands(rollup.text_files),
            pluralize(rollup.text_files, "file", "files"),
            format_thousands_u64(rollup.text_bytes),
            format_thousands_u64(rollup.estimated_text_tokens)
        )?;
    }
    Ok(())
}

fn render_binary_assets_section(
    census: &CaseloadCensus,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    let binary_rollups: Vec<&CensusDirectoryRollup> = census
        .directory_rollups
        .iter()
        .filter(|rollup| rollup.binary_files > 0)
        .collect();

    if binary_rollups.is_empty() {
        return Ok(());
    }

    writeln!(
        stdout,
        "  Binary Assets ({} {}, {} {}, {} bytes):",
        format_thousands(binary_rollups.len()),
        pluralize(binary_rollups.len(), "dir", "dirs"),
        format_thousands(census.binary_files),
        pluralize(census.binary_files, "file", "files"),
        format_thousands_u64(census.binary_bytes)
    )?;
    for rollup in binary_rollups {
        let tags = top_file_type_tags(&rollup.binary_file_type_counts);
        let tag_suffix = if tags.is_empty() {
            String::new()
        } else {
            format!(" · {}", tags.join(", "))
        };
        writeln!(
            stdout,
            "    - {} ({} {}, {} bytes{tag_suffix})",
            rollup.directory,
            format_thousands(rollup.binary_files),
            pluralize(rollup.binary_files, "file", "files"),
            format_thousands_u64(rollup.binary_bytes)
        )?;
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
            "  {glyph} census    : {} {} (truncated at --census-max-files {}){suffix}",
            format_thousands(census.total_files),
            pluralize(census.total_files, "file", "files"),
            format_thousands(census.max_files_limit)
        );
    }

    let dir_count = census.directory_rollups.len();
    let dir_word = pluralize(dir_count, "top-level dir", "top-level dirs");
    if census.binary_files == 0 {
        writeln!(
            stdout,
            "  {glyph} census    : {} text {} ({} est. tokens) across {} {dir_word}{suffix}",
            format_thousands(census.text_files),
            pluralize(census.text_files, "file", "files"),
            format_thousands_u64(census.estimated_text_tokens),
            format_thousands(dir_count)
        )
    } else if census.text_files == 0 {
        writeln!(
            stdout,
            "  {glyph} census    : {} binary {} across {} {dir_word}{suffix}",
            format_thousands(census.binary_files),
            pluralize(census.binary_files, "file", "files"),
            format_thousands(dir_count)
        )
    } else {
        writeln!(
            stdout,
            "  {glyph} census    : {} text {} ({} est. tokens), {} binary {} across {} {dir_word}{suffix}",
            format_thousands(census.text_files),
            pluralize(census.text_files, "file", "files"),
            format_thousands_u64(census.estimated_text_tokens),
            format_thousands(census.binary_files),
            pluralize(census.binary_files, "file", "files"),
            format_thousands(dir_count)
        )
    }
}
