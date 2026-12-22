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

//! Oversized exhibit chunking for discriminative `admit` screening (`docs/architecture/nodes/admit.md` §4).

use crate::spans::{ExhibitLine, parse_snapshot_lines, render_exhibit_lines, tile_exhibit_lines};

/// Maximum body characters per candidate exhibit chunk in `admit`.
pub(super) const MAX_MICRO_EXHIBIT_CHARS: usize = 8_192;

/// Upper bound on chunks generated per exhibit (64 * 8 KB = 512 KB) to prevent pathological
/// vendored or generated files from exploding discriminative API calls.
pub(super) const MAX_ADMIT_CHUNKS_PER_EXHIBIT: usize = 64;

/// One bounded body chunk of a candidate file exhibit paired with its optional 1-based line range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ChunkedBody {
    pub(super) content: String,
    pub(super) line_range: Option<(usize, usize)>,
}

/// Partitions an expanded unified diff [`ExhibitLine`] stream into bounded chunks of at most
/// `max_chars` characters, preserving hunk boundaries whenever possible so head context cannot
/// starve or truncate downstream hunks.
pub(super) fn partition_diff_lines(lines: &[ExhibitLine], max_chars: usize) -> Vec<ChunkedBody> {
    if lines.is_empty() {
        return vec![ChunkedBody {
            content: String::new(),
            line_range: None,
        }];
    }

    let full = render_exhibit_lines(lines);
    if full.chars().count() <= max_chars {
        return vec![ChunkedBody {
            content: full,
            line_range: compute_line_range(lines),
        }];
    }

    let blocks = split_diff_into_blocks(lines);
    let mut bounded_blocks: Vec<ChunkedBody> = Vec::with_capacity(blocks.len());
    for block in blocks {
        let rendered = render_exhibit_lines(block);
        if rendered.chars().count() <= max_chars {
            bounded_blocks.push(ChunkedBody {
                content: rendered,
                line_range: compute_line_range(block),
            });
        } else {
            bounded_blocks.extend(split_lines_to_chunks(block, max_chars, true));
        }
    }

    cap_chunks(pack_bounded_blocks(bounded_blocks, max_chars), "patch")
}

/// Named-field input for partitioning a workspace file snapshot into bounded chunks.
#[derive(Debug, Clone, Copy)]
pub(super) struct SnapshotChunkInput<'a> {
    pub(super) file_path: &'a str,
    pub(super) content: &'a str,
    pub(super) max_chars: usize,
}

/// Partitions a full-file workspace snapshot into bounded chunks of at most `max_chars`
/// characters. Files fitting within `max_chars` remain a single unchanged chunk with zero
/// overhead; oversized files are tiled along structural boundaries and packed with 1-based line
/// numbers.
pub(super) fn partition_snapshot_text(input: SnapshotChunkInput<'_>) -> Vec<ChunkedBody> {
    let SnapshotChunkInput {
        file_path,
        content,
        max_chars,
    } = input;
    if content.chars().count() <= max_chars {
        return vec![ChunkedBody {
            content: content.to_string(),
            line_range: None,
        }];
    }

    let lines = parse_snapshot_lines(content);
    if lines.is_empty() {
        return vec![ChunkedBody {
            content: content.to_string(),
            line_range: None,
        }];
    }

    let spans = tile_exhibit_lines(file_path, &lines);
    let mut chunks: Vec<ChunkedBody> = Vec::new();
    let mut pending_range: Option<(usize, usize)> = None;

    for span in spans {
        let span_slice = &lines[span.start_idx..span.end_idx];
        let span_rendered = render_exhibit_lines(span_slice);
        if span_rendered.chars().count() > max_chars {
            if let Some((start_idx, end_idx)) = pending_range.take() {
                chunks.push(render_line_slice_chunk(&lines[start_idx..end_idx]));
            }
            chunks.extend(split_lines_to_chunks(span_slice, max_chars, false));
            continue;
        }

        match pending_range {
            Some((cur_start, cur_end)) => {
                let merged_end = cur_end.max(span.end_idx);
                let merged_chars = rendered_char_len(&lines[cur_start..merged_end]);
                if merged_chars <= max_chars {
                    pending_range = Some((cur_start, merged_end));
                } else {
                    chunks.push(render_line_slice_chunk(&lines[cur_start..cur_end]));
                    pending_range = Some((span.start_idx, span.end_idx));
                }
            }
            None => {
                pending_range = Some((span.start_idx, span.end_idx));
            }
        }
    }

    if let Some((start_idx, end_idx)) = pending_range {
        chunks.push(render_line_slice_chunk(&lines[start_idx..end_idx]));
    }

    cap_chunks(chunks, "file snapshot")
}

fn split_diff_into_blocks(lines: &[ExhibitLine]) -> Vec<&[ExhibitLine]> {
    let mut blocks = Vec::new();
    let mut start = 0usize;
    for (idx, line) in lines.iter().enumerate() {
        if line.is_hunk_header && idx > start {
            blocks.push(&lines[start..idx]);
            start = idx;
        }
    }
    if start < lines.len() {
        blocks.push(&lines[start..]);
    }
    blocks
}

fn split_lines_to_chunks(
    lines: &[ExhibitLine],
    max_chars: usize,
    repeat_hunk_header: bool,
) -> Vec<ChunkedBody> {
    let (hunk_header, body_lines) = if repeat_hunk_header
        && let Some((first, rest)) = lines.split_first()
        && first.is_hunk_header
        && first.rendered.chars().count() + 1 < max_chars / 2
    {
        (Some(first), rest)
    } else {
        (None, lines)
    };

    let header_chars = hunk_header.map_or(0, |h| h.rendered.chars().count() + 1);
    let mut out = Vec::new();
    let mut cur_lines: Vec<&ExhibitLine> = Vec::new();
    let mut cur_chars = header_chars;

    let flush = |cur: &mut Vec<&ExhibitLine>, out: &mut Vec<ChunkedBody>| {
        if cur.is_empty() {
            return;
        }
        let mut text = String::new();
        if let Some(hdr) = hunk_header {
            text.push_str(&hdr.rendered);
            text.push('\n');
        }
        for (i, line) in cur.iter().enumerate() {
            if i > 0 {
                text.push('\n');
            }
            text.push_str(&line.rendered);
        }
        let line_range = compute_line_range_refs(cur, hunk_header);
        out.push(ChunkedBody {
            content: text,
            line_range,
        });
        cur.clear();
    };

    for line in body_lines {
        let line_chars = line.rendered.chars().count();
        if header_chars + line_chars > max_chars {
            flush(&mut cur_lines, &mut out);
            cur_chars = header_chars;
            let piece_budget = max_chars.saturating_sub(header_chars).max(1);
            let line_range = line
                .target_line
                .map(|ln| (ln, ln))
                .or(Some((line.anchor_line, line.anchor_line)));
            for piece in split_str_by_chars(&line.rendered, piece_budget) {
                let content = match hunk_header {
                    Some(hdr) => format!("{}\n{piece}", hdr.rendered),
                    None => piece,
                };
                out.push(ChunkedBody {
                    content,
                    line_range,
                });
            }
            continue;
        }

        let sep = usize::from(!cur_lines.is_empty());
        if !cur_lines.is_empty() && cur_chars + sep + line_chars > max_chars {
            flush(&mut cur_lines, &mut out);
            cur_chars = header_chars;
        }
        cur_chars += usize::from(!cur_lines.is_empty()) + line_chars;
        cur_lines.push(line);
    }

    flush(&mut cur_lines, &mut out);

    if out.is_empty()
        && let Some(hdr) = hunk_header
    {
        out.push(ChunkedBody {
            content: hdr.rendered.clone(),
            line_range: Some((hdr.anchor_line, hdr.anchor_line)),
        });
    }
    out
}

fn pack_bounded_blocks(blocks: Vec<ChunkedBody>, max_chars: usize) -> Vec<ChunkedBody> {
    let mut chunks: Vec<ChunkedBody> = Vec::new();
    let mut cur_content = String::new();
    let mut cur_chars = 0usize;
    let mut cur_range: Option<(usize, usize)> = None;

    for block in blocks {
        let block_chars = block.content.chars().count();
        let sep = usize::from(!cur_content.is_empty());
        if !cur_content.is_empty() && cur_chars + sep + block_chars > max_chars {
            chunks.push(ChunkedBody {
                content: std::mem::take(&mut cur_content),
                line_range: cur_range.take(),
            });
            cur_chars = 0;
        }
        if !cur_content.is_empty() {
            cur_content.push('\n');
            cur_chars += 1;
        }
        cur_content.push_str(&block.content);
        cur_chars += block_chars;
        cur_range = merge_ranges(cur_range, block.line_range);
    }

    if !cur_content.is_empty() {
        chunks.push(ChunkedBody {
            content: cur_content,
            line_range: cur_range,
        });
    }
    chunks
}

fn cap_chunks(mut chunks: Vec<ChunkedBody>, label: &str) -> Vec<ChunkedBody> {
    if chunks.len() > MAX_ADMIT_CHUNKS_PER_EXHIBIT {
        let omitted = chunks.len() - MAX_ADMIT_CHUNKS_PER_EXHIBIT;
        chunks.truncate(MAX_ADMIT_CHUNKS_PER_EXHIBIT);
        if let Some(last) = chunks.last_mut() {
            last.content.push_str(&format!(
                "\n... [{omitted} additional {label} chunk(s) omitted after {MAX_ADMIT_CHUNKS_PER_EXHIBIT}-chunk ceiling]"
            ));
        }
    }
    chunks
}

fn render_line_slice_chunk(lines: &[ExhibitLine]) -> ChunkedBody {
    ChunkedBody {
        content: render_exhibit_lines(lines),
        line_range: compute_line_range(lines),
    }
}

fn rendered_char_len(lines: &[ExhibitLine]) -> usize {
    if lines.is_empty() {
        return 0;
    }
    lines
        .iter()
        .map(|l| l.rendered.chars().count())
        .sum::<usize>()
        + lines.len().saturating_sub(1)
}

fn split_str_by_chars(text: &str, max_chars: usize) -> Vec<String> {
    if text.is_empty() {
        return vec![String::new()];
    }
    let mut pieces = Vec::new();
    let mut start_byte = 0usize;
    let mut count = 0usize;
    for (byte_idx, _) in text.char_indices() {
        if count == max_chars {
            pieces.push(text[start_byte..byte_idx].to_string());
            start_byte = byte_idx;
            count = 0;
        }
        count += 1;
    }
    if start_byte < text.len() {
        pieces.push(text[start_byte..].to_string());
    }
    pieces
}

fn compute_line_range(lines: &[ExhibitLine]) -> Option<(usize, usize)> {
    let mut min_line: Option<usize> = None;
    let mut max_line: Option<usize> = None;
    for line in lines {
        if let Some(ln) = line.target_line {
            min_line = Some(min_line.map_or(ln, |m| m.min(ln)));
            max_line = Some(max_line.map_or(ln, |m| m.max(ln)));
        }
    }
    if let (Some(lo), Some(hi)) = (min_line, max_line) {
        return Some((lo, hi));
    }
    for line in lines {
        let ln = line.anchor_line;
        min_line = Some(min_line.map_or(ln, |m| m.min(ln)));
        max_line = Some(max_line.map_or(ln, |m| m.max(ln)));
    }
    min_line.zip(max_line)
}

fn compute_line_range_refs(
    lines: &[&ExhibitLine],
    fallback_header: Option<&ExhibitLine>,
) -> Option<(usize, usize)> {
    let mut min_line: Option<usize> = None;
    let mut max_line: Option<usize> = None;
    for line in lines {
        if let Some(ln) = line.target_line {
            min_line = Some(min_line.map_or(ln, |m| m.min(ln)));
            max_line = Some(max_line.map_or(ln, |m| m.max(ln)));
        }
    }
    if let (Some(lo), Some(hi)) = (min_line, max_line) {
        return Some((lo, hi));
    }
    for line in lines {
        let ln = line.anchor_line;
        min_line = Some(min_line.map_or(ln, |m| m.min(ln)));
        max_line = Some(max_line.map_or(ln, |m| m.max(ln)));
    }
    min_line
        .zip(max_line)
        .or_else(|| fallback_header.map(|h| (h.anchor_line, h.anchor_line)))
}

fn merge_ranges(a: Option<(usize, usize)>, b: Option<(usize, usize)>) -> Option<(usize, usize)> {
    match (a, b) {
        (Some((a_lo, a_hi)), Some((b_lo, b_hi))) => Some((a_lo.min(b_lo), a_hi.max(b_hi))),
        (Some(r), None) | (None, Some(r)) => Some(r),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spans::{DiffHeadBudget, DiffHeadExpandInput, expand_diff_patch_lines};
    use std::fmt::Write as _;

    mod snapshot_chunking {
        use super::*;

        #[test]
        fn test_small_snapshot_remains_single_chunk() {
            let content = "fn main() {\n    println!(\"hi\");\n}\n";
            let chunks = partition_snapshot_text(SnapshotChunkInput {
                file_path: "src/main.rs",
                content,
                max_chars: MAX_MICRO_EXHIBIT_CHARS,
            });
            assert_eq!(chunks.len(), 1);
            assert_eq!(chunks[0].content, content);
            assert_eq!(chunks[0].line_range, None);
        }

        #[test]
        fn test_oversized_snapshot_partitions_past_8kb_boundary() {
            let mut content = String::new();
            for i in 1..=320 {
                let _ = writeln!(
                    content,
                    "pub fn helper_{i:03}() -> &'static str {{ \"{}\" }}",
                    "z".repeat(40)
                );
            }
            content.push_str(
                "\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn late_target_test() {}\n}\n",
            );

            let chunks = partition_snapshot_text(SnapshotChunkInput {
                file_path: "src/audit/mod.rs",
                content: &content,
                max_chars: MAX_MICRO_EXHIBIT_CHARS,
            });
            assert!(chunks.len() >= 3);
            for chunk in &chunks {
                assert!(chunk.content.chars().count() <= MAX_MICRO_EXHIBIT_CHARS);
                assert!(chunk.line_range.is_some());
            }
            assert!(
                chunks
                    .iter()
                    .any(|c| c.content.contains("late_target_test")),
                "late #[cfg(test)] module must appear in a chunk"
            );
        }
    }

    mod diff_chunking {
        use super::*;

        #[test]
        fn test_diff_head_context_cannot_starve_late_hunks() {
            let mut post_patch = String::new();
            for i in 1..=980 {
                if i <= 80 {
                    let _ = writeln!(
                        post_patch,
                        "// header preamble line {i:03}: {}",
                        "x".repeat(40)
                    );
                } else if (120..=260).contains(&i) {
                    let _ = writeln!(
                        post_patch,
                        "fn prod_{i}() {{ let _v = \"{}\"; }}",
                        "p".repeat(45)
                    );
                } else if i == 970 {
                    let _ = writeln!(post_patch, "#[cfg(test)]");
                } else if i == 971 {
                    let _ = writeln!(
                        post_patch,
                        "fn test_late_hunk() {{ assert_eq!(reqs[0], 1); }}"
                    );
                } else {
                    let _ = writeln!(post_patch, "// filler line {i}");
                }
            }

            let mut patch = String::from("@@ -120,2 +120,141 @@\n");
            for i in 120..=260 {
                let _ = writeln!(
                    patch,
                    "+fn prod_{i}() {{ let _v = \"{}\"; }}",
                    "p".repeat(45)
                );
            }
            patch.push_str(
                "@@ -969,2 +969,4 @@\n // filler line 969\n+#[cfg(test)]\n+fn test_late_hunk() { assert_eq!(reqs[0], 1); }\n // filler line 972\n",
            );

            let lines = expand_diff_patch_lines(DiffHeadExpandInput {
                path: "src/audit/mod.rs",
                patch: &patch,
                post_patch_content: Some(&post_patch),
                budget: DiffHeadBudget(crate::spans::DEFAULT_DIFF_HEAD_LINES),
            });
            let chunks = partition_diff_lines(&lines, MAX_MICRO_EXHIBIT_CHARS);

            assert!(
                chunks.len() >= 2,
                "oversized diff must partition into >=2 chunks"
            );
            for chunk in &chunks {
                assert!(
                    chunk.content.chars().count() <= MAX_MICRO_EXHIBIT_CHARS,
                    "chunk exceeded MAX_MICRO_EXHIBIT_CHARS"
                );
            }
            assert!(
                chunks[0].content.contains("header preamble line 001"),
                "first chunk retains head context"
            );
            assert!(
                chunks.iter().any(|c| c.content.contains("test_late_hunk")),
                "late #[cfg(test)] hunk must not be starved or truncated"
            );
        }

        #[test]
        fn test_oversized_single_hunk_splits_by_lines_and_repeats_header() {
            let mut patch = String::from("@@ -1,1 +1,220 @@ fn big()\n");
            for i in 1..=220 {
                let _ = writeln!(patch, "+let line_{i:03} = \"{}\";", "a".repeat(60));
            }
            let lines = expand_diff_patch_lines(DiffHeadExpandInput {
                path: "src/big.rs",
                patch: &patch,
                post_patch_content: None,
                budget: DiffHeadBudget(0),
            });
            let chunks = partition_diff_lines(&lines, MAX_MICRO_EXHIBIT_CHARS);
            assert!(chunks.len() >= 2);
            for chunk in &chunks {
                assert!(chunk.content.chars().count() <= MAX_MICRO_EXHIBIT_CHARS);
                assert!(
                    chunk.content.starts_with("@@ -1,1 +1,220 @@ fn big()"),
                    "each split hunk chunk should retain hunk header context"
                );
            }
            assert!(chunks.last().unwrap().content.contains("line_220"));
        }
    }
}
