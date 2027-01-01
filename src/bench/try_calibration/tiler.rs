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

//! Universal layout and diff-block sub-span tiler for `try` localization calibration.

use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

const MAX_DENSE_SPAN_LINES: usize = 12;
const TARGET_SUBWINDOW_LINES: usize = 6;
const SUBWINDOW_OVERLAP_LINES: usize = 1;

/// Inclusive 1-based line coordinate range within a target exhibit file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct LineRange {
    /// Inclusive 1-based post-image start line (`>= 1`).
    pub start_line: usize,
    /// Inclusive 1-based post-image end line (`>= start_line`).
    pub end_line: usize,
}

impl LineRange {
    /// Returns `true` when `self` and `other` share at least one 1-based line.
    #[must_use]
    pub fn overlaps(self, other: Self) -> bool {
        self.start_line <= other.end_line && other.start_line <= self.end_line
    }

    /// Returns the number of 1-based lines covered by this inclusive range.
    #[must_use]
    pub fn line_count(self) -> usize {
        self.end_line.saturating_sub(self.start_line) + 1
    }
}

/// One parsed line from a unified diff with its 1-based post-image line number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DiffLine {
    pub(super) line_num: usize,
    pub(super) prefix: char,
    pub(super) text: String,
}

/// One language-agnostic sub-span candidate produced by layout/diff-block tiling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SubSpanCandidate {
    pub(super) span_id: String,
    pub(super) range: LineRange,
    pub(super) lines: Vec<DiffLine>,
}

/// Parses a unified diff patch into ordered post-image [`DiffLine`] records.
///
/// Deleted (`-`) lines are skipped so line numbers remain monotonically anchored to the
/// post-image coordinate space used by `audit` annotations.
pub(super) fn parse_post_image_diff_lines(patch: &str) -> Vec<DiffLine> {
    let mut out = Vec::new();
    let mut cur_line: usize = 1;

    for raw in patch.lines() {
        if let Some(hunk_start) = parse_hunk_new_start(raw) {
            cur_line = hunk_start;
            continue;
        }
        if raw.starts_with("--- ")
            || raw.starts_with("+++ ")
            || raw.starts_with("diff --git")
            || raw.starts_with("index ")
            || raw.starts_with('\\')
        {
            continue;
        }
        let Some(first) = raw.chars().next() else {
            continue;
        };
        match first {
            '-' => {}
            '+' => {
                out.push(DiffLine {
                    line_num: cur_line,
                    prefix: '+',
                    text: raw[1..].to_string(),
                });
                cur_line += 1;
            }
            ' ' => {
                out.push(DiffLine {
                    line_num: cur_line,
                    prefix: ' ',
                    text: raw[1..].to_string(),
                });
                cur_line += 1;
            }
            _ => {
                out.push(DiffLine {
                    line_num: cur_line,
                    prefix: ' ',
                    text: raw.to_string(),
                });
                cur_line += 1;
            }
        }
    }

    out
}

fn parse_hunk_new_start(line: &str) -> Option<usize> {
    if !line.starts_with("@@ ") {
        return None;
    }
    let plus_pos = line.find('+')?;
    let after_plus = &line[plus_pos + 1..];
    let digits: String = after_plus
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    let parsed = digits.parse::<usize>().ok()?;
    Some(parsed.max(1))
}

fn is_comment_or_annotation_line(text: &str) -> bool {
    let trimmed = text.trim_start();
    trimmed.starts_with("//")
        || trimmed.starts_with('#')
        || trimmed.starts_with("/*")
        || trimmed.starts_with('*')
        || trimmed.starts_with("--")
        || trimmed.starts_with('@')
        || trimmed.starts_with("#[")
}

/// Partitions unified diff lines into tight, language-agnostic sub-span candidates in ascending
/// line order, gluing leading comments/annotations to the block immediately below and subdividing
/// dense blocks into overlapping sub-windows.
pub(super) fn tile_diff_subspans(patch: &str) -> Vec<SubSpanCandidate> {
    let lines = parse_post_image_diff_lines(patch);
    if lines.is_empty() {
        return Vec::new();
    }

    let mut raw_blocks: Vec<Vec<DiffLine>> = Vec::new();
    let mut current: Vec<DiffLine> = Vec::new();

    for line in lines {
        let is_blank = line.text.trim().is_empty();
        let line_gap = current
            .last()
            .is_some_and(|prev| line.line_num > prev.line_num + 1);
        if line_gap && !current.is_empty() {
            raw_blocks.push(std::mem::take(&mut current));
        }
        if is_blank {
            if !current.is_empty()
                && !current
                    .iter()
                    .all(|item| is_comment_or_annotation_line(&item.text))
            {
                raw_blocks.push(std::mem::take(&mut current));
            }
            continue;
        }
        current.push(line);
    }
    if !current.is_empty() {
        raw_blocks.push(current);
    }

    // Subdivide dense blocks (> MAX_DENSE_SPAN_LINES) into overlapping windows.
    let mut windowed: Vec<Vec<DiffLine>> = Vec::new();
    for block in raw_blocks {
        if block.len() <= MAX_DENSE_SPAN_LINES {
            windowed.push(block);
            continue;
        }
        let mut pos = 0usize;
        while pos < block.len() {
            let end = (pos + TARGET_SUBWINDOW_LINES).min(block.len());
            windowed.push(block[pos..end].to_vec());
            if end == block.len() {
                break;
            }
            pos = end.saturating_sub(SUBWINDOW_OVERLAP_LINES).max(pos + 1);
        }
    }

    let mut spans: Vec<SubSpanCandidate> = windowed
        .into_iter()
        .enumerate()
        .filter_map(|(idx, block)| {
            let first = block.first()?;
            let last = block.last()?;
            Some(SubSpanCandidate {
                span_id: format!("S{}", idx + 1),
                range: LineRange {
                    start_line: first.line_num,
                    end_line: last.line_num,
                },
                lines: block,
            })
        })
        .collect();
    spans.sort_by_key(|span| (span.range.start_line, span.range.end_line));
    spans
}

/// Renders a unified diff exhibit with explicit `[SPAN S#]` lexical fences so a shared-prefix
/// decision pass can evaluate whole-exhibit and per-span nouls in a single forward pass.
pub(super) fn render_fenced_diff_exhibit(virtual_path: &str, spans: &[SubSpanCandidate]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "### Exhibit: `{virtual_path}`");
    for span in spans {
        let _ = writeln!(
            out,
            "\n[SPAN {}] (`{}` L{}..L{})",
            span.span_id, virtual_path, span.range.start_line, span.range.end_line
        );
        for line in &span.lines {
            let _ = writeln!(out, "{:>4} | {}{}", line.line_num, line.prefix, line.text);
        }
        let _ = writeln!(out, "[/SPAN {}]", span.span_id);
    }
    out
}
