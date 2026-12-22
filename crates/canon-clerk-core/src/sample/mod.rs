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

//! Branch D (`sample`): Deterministic bounded repository sampling stage
//! (`docs/architecture/nodes/sample.md`).

mod options;
mod weights;

pub use options::{
    DEFAULT_SAMPLE_MAX_FILE_CHARS_NONZERO, DEFAULT_SAMPLE_MAX_FILES_NONZERO,
    DEFAULT_SAMPLE_MAX_TOTAL_CHARS_NONZERO, ENV_SAMPLE_MAX_FILE_CHARS, ENV_SAMPLE_MAX_FILES,
    ENV_SAMPLE_MAX_TOTAL_CHARS, ENV_SAMPLE_SEED, ENV_SAMPLE_STRATEGY, SampleError, SampleOptions,
    resolve_sample_max_file_chars, resolve_sample_max_files, resolve_sample_max_total_chars,
    resolve_sample_seed, resolve_sample_strategy,
};

use crate::caseload::{
    Caseload, CaseloadCensus, CaseloadSample, CensusEntry, SampleDirectoryCoverage, SampleEntry,
    SampleSkipReason, SampleSkippedEntry, SampleStopReason,
};
use crate::policy::ContentClass;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;
use weights::rank_candidates;

/// Executes Branch D (`sample`) over `caseload.census` against `root_dir`, enriching `.sample`
/// on `caseload` without mutating any pre-existing namespaces.
///
/// # Errors
///
/// Returns [`SampleError::MissingCensus`] when `caseload.census` is `None`,
/// [`SampleError::EmptySeed`] when `options.seed` is blank, or
/// [`SampleError::MissingOrUnreadableRoot`] / [`SampleError::NotADirectory`] when `root_dir`
/// cannot be read.
pub fn execute_sample_on_disk(
    caseload: &Caseload,
    root_dir: &Path,
    options: &SampleOptions,
) -> Result<Caseload, SampleError> {
    let census = caseload.census.as_ref().ok_or(SampleError::MissingCensus)?;
    if options.seed.trim().is_empty() {
        return Err(SampleError::EmptySeed {
            name: "--sample-seed",
        });
    }
    validate_target_root(root_dir)?;

    let sample = sample_from_census(census, root_dir, options);
    Ok(caseload.clone().with_sample(sample))
}

fn validate_target_root(root_dir: &Path) -> Result<(), SampleError> {
    let meta = fs::metadata(root_dir).map_err(|err| SampleError::MissingOrUnreadableRoot {
        path: root_dir.to_path_buf(),
        message: err.to_string(),
    })?;
    if !meta.is_dir() {
        return Err(SampleError::NotADirectory {
            path: root_dir.to_path_buf(),
        });
    }
    fs::read_dir(root_dir).map_err(|err| SampleError::MissingOrUnreadableRoot {
        path: root_dir.to_path_buf(),
        message: err.to_string(),
    })?;
    Ok(())
}

struct PartitionedCensus<'a> {
    eligible: Vec<&'a CensusEntry>,
    excluded_binary_files: usize,
    coverage_map: BTreeMap<String, SampleDirectoryCoverage>,
}

fn partition_census_entries(census: &CaseloadCensus) -> PartitionedCensus<'_> {
    let mut eligible: Vec<&CensusEntry> = Vec::new();
    let mut excluded_binary_files: usize = 0;
    let mut coverage_map: BTreeMap<String, SampleDirectoryCoverage> = BTreeMap::new();

    for entry in &census.entries {
        match entry.content_class {
            ContentClass::Text => {
                eligible.push(entry);
                let dir = top_level_directory(&entry.path).to_string();
                let cov =
                    coverage_map
                        .entry(dir.clone())
                        .or_insert_with(|| SampleDirectoryCoverage {
                            directory: dir,
                            eligible_text_files: 0,
                            sampled_files: 0,
                            sampled_chars: 0,
                            sampled_estimated_tokens: 0,
                        });
                cov.eligible_text_files += 1;
            }
            ContentClass::Binary => {
                excluded_binary_files += 1;
            }
        }
    }

    PartitionedCensus {
        eligible,
        excluded_binary_files,
        coverage_map,
    }
}

fn sample_from_census(
    census: &CaseloadCensus,
    root_dir: &Path,
    options: &SampleOptions,
) -> CaseloadSample {
    let PartitionedCensus {
        eligible,
        excluded_binary_files,
        mut coverage_map,
    } = partition_census_entries(census);

    let eligible_text_files = eligible.len();
    let max_files_limit = options.max_files.get();
    let max_file_chars_limit = options.max_file_chars.get();
    let max_total_chars_limit = options.max_total_chars.get();
    let per_file_cap = max_file_chars_limit.min(max_total_chars_limit);
    let ranked = rank_candidates(&eligible, &options.seed, options.strategy, per_file_cap);

    let mut entries: Vec<SampleEntry> = Vec::new();
    let mut skipped_entries: Vec<SampleSkippedEntry> = Vec::new();
    let mut remaining_chars = max_total_chars_limit;
    let mut sampled_bytes: u64 = 0;
    let mut sampled_chars: usize = 0;
    let mut sampled_estimated_tokens: u64 = 0;
    let mut hit_max_files = false;
    let mut hit_char_budget = false;
    let mut oversized_seen = false;

    for candidate in &ranked {
        if entries.len() >= max_files_limit {
            hit_max_files = true;
            break;
        }
        if remaining_chars == 0 {
            hit_char_budget = true;
            break;
        }

        // Zero-open pre-checks using UTF-8 bounds (chars <= bytes <= chars * 4):
        // 1) Individually exceeds per-file cap -> record as oversized and continue.
        if candidate.entry.bytes > (per_file_cap as u64).saturating_mul(4) {
            oversized_seen = true;
            skipped_entries.push(SampleSkippedEntry {
                path: candidate.entry.path.clone(),
                reason: SampleSkipReason::Oversized,
            });
            continue;
        }
        // 2) Guaranteed within per-file cap yet exceeds remaining_chars -> stop cleanly.
        if !entries.is_empty()
            && candidate.entry.bytes <= per_file_cap as u64
            && candidate.entry.bytes > (remaining_chars as u64).saturating_mul(4)
        {
            hit_char_budget = true;
            break;
        }

        let file_path = root_dir.join(&candidate.entry.path);
        match read_bounded_utf8_file(&file_path, per_file_cap) {
            Ok(metrics) if metrics.chars > remaining_chars => {
                hit_char_budget = true;
                break;
            }
            Ok(metrics) => {
                let rank = entries.len() + 1;
                remaining_chars -= metrics.chars;
                sampled_bytes = sampled_bytes.saturating_add(metrics.bytes);
                sampled_chars = sampled_chars.saturating_add(metrics.chars);
                sampled_estimated_tokens =
                    sampled_estimated_tokens.saturating_add(metrics.estimated_tokens);
                update_directory_coverage(&mut coverage_map, &candidate.entry.path, &metrics);
                entries.push(build_sample_entry(candidate, &metrics, rank));
            }
            Err(reason) => {
                oversized_seen |= reason == SampleSkipReason::Oversized;
                skipped_entries.push(SampleSkippedEntry {
                    path: candidate.entry.path.clone(),
                    reason,
                });
            }
        }
    }

    let stop_reason = if hit_max_files {
        SampleStopReason::MaxFiles
    } else if hit_char_budget || oversized_seen {
        SampleStopReason::MaxTotalChars
    } else {
        SampleStopReason::Exhausted
    };

    entries.sort_by(|a, b| a.path.cmp(&b.path));
    skipped_entries.sort_by(|a, b| a.path.cmp(&b.path));
    let directory_coverage: Vec<SampleDirectoryCoverage> = coverage_map.into_values().collect();
    let sampled_files = entries.len();

    CaseloadSample {
        strategy: options.strategy,
        seed: options.seed.clone(),
        max_files_limit,
        max_file_chars_limit,
        max_total_chars_limit,
        stop_reason,
        census_truncated: census.truncated,
        eligible_text_files,
        excluded_binary_files,
        sampled_files,
        sampled_bytes,
        sampled_chars,
        sampled_estimated_tokens,
        entries,
        directory_coverage,
        skipped_entries,
    }
}

struct ReadFileMetrics {
    bytes: u64,
    chars: usize,
    estimated_tokens: u64,
}

fn read_bounded_utf8_file(
    path: &Path,
    max_chars: usize,
) -> Result<ReadFileMetrics, SampleSkipReason> {
    let file = File::open(path).map_err(map_io_error)?;
    let max_bytes = max_chars.saturating_mul(4).saturating_add(1);
    let mut buf = Vec::new();
    file.take(max_bytes as u64)
        .read_to_end(&mut buf)
        .map_err(map_io_error)?;

    if buf.len() >= max_bytes {
        return Err(SampleSkipReason::Oversized);
    }

    let text = std::str::from_utf8(&buf).map_err(|_| SampleSkipReason::NonUtf8)?;
    let chars = text.chars().count();
    if chars > max_chars {
        return Err(SampleSkipReason::Oversized);
    }
    let bytes = buf.len() as u64;
    Ok(ReadFileMetrics {
        bytes,
        chars,
        estimated_tokens: bytes / 4,
    })
}

fn map_io_error(err: io::Error) -> SampleSkipReason {
    match err.kind() {
        io::ErrorKind::PermissionDenied => SampleSkipReason::PermissionDenied,
        io::ErrorKind::NotFound => SampleSkipReason::NotFound,
        _ => SampleSkipReason::IoError,
    }
}

fn build_sample_entry(
    candidate: &weights::RankedCandidate<'_>,
    metrics: &ReadFileMetrics,
    rank: usize,
) -> SampleEntry {
    SampleEntry {
        path: candidate.entry.path.clone(),
        bytes: metrics.bytes,
        chars: metrics.chars,
        estimated_tokens: metrics.estimated_tokens,
        content_class: ContentClass::Text,
        file_types: candidate.entry.file_types.clone(),
        weight: candidate.weight,
        rank,
    }
}

fn update_directory_coverage(
    coverage_map: &mut BTreeMap<String, SampleDirectoryCoverage>,
    path: &str,
    metrics: &ReadFileMetrics,
) {
    let dir = top_level_directory(path);
    if let Some(cov) = coverage_map.get_mut(dir) {
        cov.sampled_files += 1;
        cov.sampled_chars = cov.sampled_chars.saturating_add(metrics.chars);
        cov.sampled_estimated_tokens = cov
            .sampled_estimated_tokens
            .saturating_add(metrics.estimated_tokens);
    }
}

fn top_level_directory(path: &str) -> &str {
    path.split_once('/').map_or(".", |(dir, _)| dir)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod weight_tests;
