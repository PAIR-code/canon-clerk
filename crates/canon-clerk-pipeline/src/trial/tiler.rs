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

//! Universal language-agnostic layout and diff-block sub-span tiler for `trial`
//! (`docs/architecture/nodes/trial.md` §4.2).

use crate::spans::ExhibitLine;
use std::fmt::Write as _;

const MAX_DENSE_SPAN_LINES: usize = 12;
const TARGET_SUBWINDOW_LINES: usize = 6;
const SUBWINDOW_OVERLAP_LINES: usize = 1;

/// One post-image exhibit line with its 1-based line coordinate and diff marker (`+` or ` `).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TiledExhibitLine {
    pub(super) line_num: usize,
    pub(super) prefix: char,
    pub(super) text: String,
}

/// One language-agnostic sub-span candidate produced by layout/diff-block tiling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TrialSubSpan {
    pub(super) span_id: String,
    pub(super) file_path: String,
    pub(super) start_line: usize,
    pub(super) end_line: usize,
    pub(super) lines: Vec<TiledExhibitLine>,
}

/// Projects 1-based post-image [`ExhibitLine`] records into ordered [`TiledExhibitLine`] entries,
/// skipping hunk headers and `-` deletions so line coordinates stay anchored to the post-image file.
pub(super) fn post_image_lines_from_exhibit(
    exhibit_lines: &[ExhibitLine],
) -> Vec<TiledExhibitLine> {
    exhibit_lines
        .iter()
        .filter_map(|line| {
            let line_num = line.target_line?;
            if line.is_hunk_header || line.is_deletion {
                return None;
            }
            let prefix = if line.rendered.starts_with('+') {
                '+'
            } else {
                ' '
            };
            Some(TiledExhibitLine {
                line_num,
                prefix,
                text: line.text.clone(),
            })
        })
        .collect()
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

/// Partitions ordered post-image exhibit lines into tight, language-agnostic sub-span candidates
/// in ascending line order, gluing leading comments/annotations to the block immediately below
/// and subdividing dense blocks into overlapping sub-windows.
pub(super) fn tile_exhibit_subspans(
    file_path: &str,
    lines: Vec<TiledExhibitLine>,
    start_span_index: usize,
) -> Vec<TrialSubSpan> {
    if lines.is_empty() {
        return Vec::new();
    }

    let mut raw_blocks: Vec<Vec<TiledExhibitLine>> = Vec::new();
    let mut current: Vec<TiledExhibitLine> = Vec::new();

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

    let mut windowed: Vec<Vec<TiledExhibitLine>> = Vec::new();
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

    let mut spans: Vec<TrialSubSpan> = windowed
        .into_iter()
        .enumerate()
        .filter_map(|(offset, block)| {
            let first = block.first()?;
            let last = block.last()?;
            Some(TrialSubSpan {
                span_id: format!("S{}", start_span_index + offset),
                file_path: file_path.to_string(),
                start_line: first.line_num,
                end_line: last.line_num,
                lines: block,
            })
        })
        .collect();
    spans.sort_by_key(|span| (span.start_line, span.end_line));
    spans
}

/// Renders a tiled exhibit with explicit `[SPAN S#]` lexical fences so a shared-prefix
/// decision pass can evaluate whole-case and per-span nouls in a single forward pass.
pub(crate) fn render_fenced_exhibit(file_path: &str, spans: &[TrialSubSpan]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "### Exhibit: `{file_path}`");
    for span in spans {
        let _ = writeln!(
            out,
            "\n[SPAN {}] (`{}` L{}..L{})",
            span.span_id, file_path, span.start_line, span.end_line
        );
        for line in &span.lines {
            let _ = writeln!(out, "{:>4} | {}{}", line.line_num, line.prefix, line.text);
        }
        let _ = writeln!(out, "[/SPAN {}]", span.span_id);
    }
    out
}
