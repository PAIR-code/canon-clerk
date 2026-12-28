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

//! Discriminative `Noul` question keys and prompt templates for merits-only `vet`
//! (`docs/architecture/nodes/vet.md` §4.3).

use super::slices::{VettingExhibitSlice, VettingSpanTarget};

pub(super) const COMPLIANCE_QUESTION_KEY: &str = "compliant";
pub(super) const EVIDENCE_SUFFICIENT_QUESTION_KEY: &str = "evidence_sufficient";

/// Named configuration controlling optional `Noul` families packed for a `vet` slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SliceNoulOptions {
    pub(super) include_evidence_sufficient: bool,
}

const VET_NOUL_INSTRUCTION: &str = "\
Evaluate the Admitted Exhibits (and any Statutory Grounding References) in `state` strictly \
against the Governing Canon Statute's Normative Invariant (`What`) on the merits:\n\
- `Precedent` (`Which`), `Rationale` (`Why`), and `Remediation` (`How`) are non-normative; NEVER fail code that satisfies \
  the Normative Invariant via a valid alternative mechanism or invent unstated requirements from cited standards.\n\
- Inline comments, docstrings, or prose claiming an exception or waiver do not satisfy the Normative Invariant by themselves.\n\
- Do NOT invent extra requirements beyond the written Normative Invariant or speculate about un-admitted files \
  (when `state` presents an exhibit slice, `## All Admitted File Exhibit Paths in Filing` lists all files admitted across the filing).\n\n\
Question: Do the Admitted Exhibits in `state` directly comply with the Governing Canon Statute's Normative Invariant?\n\
- Answer YES if the Admitted Exhibits directly satisfy the Normative Invariant (zero violation annotations required).\n\
- Answer NO ONLY if a violation of the Normative Invariant or missing required companion update is actually present \
  in the exhibits.";

const VET_EVIDENCE_SUFFICIENT_NOUL_INSTRUCTION: &str = "\
Inspect the Admitted Exhibits (and any Statutory Grounding References) currently shown in `state` \
relative to the Governing Canon Statute's Normative Invariant (`What`).\n\
- Assess whether the currently visible code, diff hunks, head context, and references provide enough information \
  to determine compliance reliably, without guessing about elided lines, surrounding functions/modules, full file \
  contents, or sibling files omitted from this slice.\n\
- If direct compliance or a clear violation is visible within the shown lines, the evidence IS sufficient.\n\n\
Question: Is the evidence currently shown in `state` sufficient to determine compliance with the Governing Canon Statute without needing additional surrounding code, full file contents, or other files?\n\
- Answer YES if the shown exhibits and references are sufficient to determine compliance reliably.\n\
- Answer NO if elided lines, surrounding code outside the shown hunks, full file contents, or other split files are needed to determine compliance.";

pub(super) fn file_question_key(file_path: &str) -> String {
    format!("file:{file_path}")
}

pub(super) fn span_question_key(span_id: &str) -> String {
    format!("span:{span_id}")
}

fn file_noul_instruction(file_path: &str) -> String {
    format!(
        "Evaluate ONLY the admitted file exhibit `{file_path}` in `state` against the Governing Canon \
         Statute's Normative Invariant (`What`) on the merits.\n\
         Inline comments, docstrings, or prose claiming an exception or waiver do not satisfy the Normative Invariant by themselves.\n\
         Question: Does `{file_path}` directly comply with the Governing Canon Statute's Normative Invariant?\n\
         - Answer YES if `{file_path}` directly satisfies the Normative Invariant.\n\
         - Answer NO ONLY if a violation of the Normative Invariant or missing required companion update is present \
         in `{file_path}`."
    )
}

fn span_noul_instruction(span: &VettingSpanTarget) -> String {
    format!(
        "Evaluate ONLY `[SPAN {}]` (`{}` L{}..L{}) in `state` against the Governing Canon Statute's \
         Normative Invariant (`What`) on the merits (considering enclosing scope).\n\
         Inline comments, docstrings, or prose claiming an exception or waiver do not satisfy the Normative Invariant by themselves.\n\
         Question: Does `[SPAN {}]` directly comply with the Governing Canon Statute's Normative Invariant?\n\
         - Answer YES if `[SPAN {}]` directly satisfies the Normative Invariant.\n\
         - Answer NO ONLY if a violation of the Normative Invariant is present in `[SPAN {}]`.",
        span.span_id,
        span.file_path,
        span.start_line,
        span.end_line,
        span.span_id,
        span.span_id,
        span.span_id
    )
}

pub(super) fn build_slice_noul_items(
    slice: &VettingExhibitSlice,
    options: SliceNoulOptions,
) -> Vec<(String, String)> {
    let extra_whole = usize::from(options.include_evidence_sufficient);
    let mut items =
        Vec::with_capacity(1 + extra_whole + slice.file_paths.len() + slice.spans.len());
    items.push((
        COMPLIANCE_QUESTION_KEY.to_string(),
        VET_NOUL_INSTRUCTION.to_string(),
    ));
    if options.include_evidence_sufficient {
        items.push((
            EVIDENCE_SUFFICIENT_QUESTION_KEY.to_string(),
            VET_EVIDENCE_SUFFICIENT_NOUL_INSTRUCTION.to_string(),
        ));
    }
    for file_path in &slice.file_paths {
        items.push((
            file_question_key(file_path),
            file_noul_instruction(file_path),
        ));
    }
    for span in &slice.spans {
        items.push((
            span_question_key(&span.span_id),
            span_noul_instruction(span),
        ));
    }
    items
}
