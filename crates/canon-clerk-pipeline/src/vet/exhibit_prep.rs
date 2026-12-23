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

//! Per-file exhibit extraction and topological span preparation for discriminative `vet` slices.

use super::slices::VettingSpanTarget;
use crate::audit::{
    extract_file_exhibit_lines, extract_file_exhibit_lines_full_file, format_file_exhibit_heading,
};
use crate::caseload::{CaseloadIntake, ExhibitAssessment};
use crate::discover::WorkspaceSnapshot;
use crate::spans::{ExhibitLine, TiledSpan, render_fenced_spans, tile_exhibit_lines};
use std::fmt::Write as _;

const SPAN_FENCE_OVERHEAD_PER_SPAN: usize = 96;

pub(super) struct PreparedFileExhibit {
    pub(super) file_path: String,
    heading: String,
    fence_lang: &'static str,
    lines: Vec<ExhibitLine>,
    tiled_spans: Vec<TiledSpan>,
    pub(super) estimated_chars: usize,
    pub(super) estimated_unfenced_chars: usize,
    fallback_body: Option<String>,
}

impl PreparedFileExhibit {
    pub(super) fn from_exhibit(
        exhibit: &ExhibitAssessment,
        intake: &CaseloadIntake,
        workspace: &WorkspaceSnapshot,
        diff_head_lines: usize,
    ) -> Self {
        let file_path = exhibit.file_path.clone();
        let heading = format_file_exhibit_heading(&file_path, exhibit, intake);
        if let Some((is_diff, lines)) =
            extract_file_exhibit_lines(&file_path, intake, workspace, diff_head_lines)
        {
            Self::from_extracted(file_path, heading, is_diff, lines)
        } else {
            Self::from_fallback(file_path, heading, intake)
        }
    }

    pub(super) fn from_exhibit_full_file(
        exhibit: &ExhibitAssessment,
        intake: &CaseloadIntake,
        workspace: &WorkspaceSnapshot,
        max_chars: usize,
    ) -> Self {
        let file_path = exhibit.file_path.clone();
        let heading = format_file_exhibit_heading(&file_path, exhibit, intake);
        if let Some((is_diff, lines)) =
            extract_file_exhibit_lines_full_file(&file_path, intake, workspace, max_chars)
        {
            Self::from_extracted(file_path, heading, is_diff, lines)
        } else {
            Self::from_fallback(file_path, heading, intake)
        }
    }

    fn from_extracted(
        file_path: String,
        heading: String,
        is_diff: bool,
        lines: Vec<ExhibitLine>,
    ) -> Self {
        let tiled_spans = tile_exhibit_lines(&file_path, &lines);
        let lines_chars: usize = lines.iter().map(|l| l.rendered.len() + 1).sum();
        let fence_overhead = if tiled_spans.len() > 1 {
            tiled_spans
                .len()
                .saturating_mul(SPAN_FENCE_OVERHEAD_PER_SPAN)
        } else {
            0
        };
        let estimated_unfenced_chars = heading.len() + lines_chars + 32;
        let estimated_chars = estimated_unfenced_chars + fence_overhead;
        Self {
            file_path,
            heading,
            fence_lang: if is_diff { "diff" } else { "text" },
            lines,
            tiled_spans,
            estimated_chars,
            estimated_unfenced_chars,
            fallback_body: None,
        }
    }

    fn from_fallback(file_path: String, heading: String, intake: &CaseloadIntake) -> Self {
        let fallback = fallback_omission_note(&file_path, intake);
        let estimated_chars = heading.len() + fallback.len() + 8;
        Self {
            file_path,
            heading,
            fence_lang: "text",
            lines: Vec::new(),
            tiled_spans: Vec::new(),
            estimated_chars,
            estimated_unfenced_chars: estimated_chars,
            fallback_body: Some(fallback),
        }
    }

    pub(super) fn span_noul_count(&self) -> usize {
        if self.tiled_spans.len() > 1 {
            self.tiled_spans.len()
        } else {
            0
        }
    }

    pub(super) fn render_into(
        &self,
        out: &mut String,
        next_span_num: &mut usize,
        include_spans: bool,
    ) -> Vec<VettingSpanTarget> {
        let _ = writeln!(out, "{}", self.heading);
        if let Some(ref note) = self.fallback_body {
            let _ = writeln!(out, "{note}\n");
            return Vec::new();
        }
        if include_spans && self.tiled_spans.len() > 1 {
            let (fenced, descs) = render_fenced_spans(
                &self.file_path,
                &self.lines,
                &self.tiled_spans,
                next_span_num,
            );
            let _ = writeln!(out, "```{}\n{fenced}\n```\n", self.fence_lang);
            descs
                .into_iter()
                .map(|(span_id, start_line, end_line)| VettingSpanTarget {
                    span_id,
                    file_path: self.file_path.clone(),
                    start_line,
                    end_line,
                })
                .collect()
        } else {
            let mut body = String::with_capacity(self.estimated_unfenced_chars);
            for line in &self.lines {
                let _ = writeln!(body, "{}", line.rendered);
            }
            if body.ends_with('\n') {
                body.pop();
            }
            let _ = writeln!(out, "```{}\n{body}\n```\n", self.fence_lang);
            Vec::new()
        }
    }
}

fn fallback_omission_note(file_path: &str, intake: &CaseloadIntake) -> String {
    if let Some(artifact) = intake.diffs.get(file_path)
        && let Some(reason) = artifact.patch_omission_reason
    {
        return format!(
            "(Diff patch omitted: {reason:?}; anchor file-level annotations at line 1.)"
        );
    }
    "(Target file materialized in workspace scope; anchor file-level annotations at line 1.)"
        .to_string()
}
