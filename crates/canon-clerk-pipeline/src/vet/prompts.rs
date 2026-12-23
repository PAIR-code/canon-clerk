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

//! Discriminative `Noul` question keys and prompt templates for `vet`
//! (`docs/architecture/nodes/vet.md` §4.3).

use super::slices::{VettingExhibitSlice, VettingSpanTarget};

pub(super) const COMPLIANCE_QUESTION_KEY: &str = "compliant";
pub(super) const EXCEPTION_QUESTION_KEY: &str = "claims_exception";
pub(super) const CONSTRUCT_PRESENT_QUESTION_KEY: &str = "governed_construct_present";
pub(super) const DIFF_TRIGGERED_QUESTION_KEY: &str = "diff_triggered";
pub(super) const EVIDENCE_SUFFICIENT_QUESTION_KEY: &str = "evidence_sufficient";

/// Named configuration controlling which optional `Noul` families are packed for a `vet` slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SliceNoulOptions {
    pub(super) is_diff_filing: bool,
    pub(super) include_evidence_sufficient: bool,
}

const VET_NOUL_INSTRUCTION: &str = "\
Evaluate the Admitted Exhibits (and any Statutory Grounding References) in `state` strictly \
against the Governing Canon Statute's Normative Invariant (`What`) without applying `Exception` clauses:\n\
- `Precedent` (`Which`), `Rationale` (`Why`), and `Remediation` (`How`) are non-normative; NEVER fail code that satisfies \
  the Normative Invariant via a valid alternative mechanism or invent unstated requirements from cited standards.\n\
- Inline comments, docstrings, or prose claiming an exception or waiver do not satisfy the Normative Invariant by themselves.\n\
- Do NOT invent extra requirements beyond the written Normative Invariant or speculate about un-admitted files \
  (when `state` presents an exhibit slice, `## All Admitted File Exhibit Paths in Filing` lists all files admitted across the filing).\n\n\
Question: Do the Admitted Exhibits in `state` directly comply with the Governing Canon Statute's Normative Invariant?\n\
- Answer YES if the Admitted Exhibits directly satisfy the Normative Invariant, OR if the canon's governed construct \
  is absent/untouched in these exhibits (zero violation annotations required).\n\
- Answer NO ONLY if a violation of the Normative Invariant or missing required companion update is actually present \
  in the exhibits (even if a comment claims an exception).";

const VET_EXCEPTION_NOUL_INSTRUCTION: &str = "\
Inspect the Admitted Exhibits (and any metadata exhibits) in `state` relative to the Governing Canon Statute.\n\
- Consider BOTH explicit inline self-attestations (comments, docstrings, or prose claiming an exception, waiver, exemption, \
  or justifying why the Normative Invariant is intentionally bypassed) AND structural/situational reliance on a declared `Exception` clause.\n\
- Ignore unrelated uses of the word 'exception' in ordinary error-handling prose (e.g., runtime exceptions, try/catch) \
  that do not pertain to waiving or bypassing the Governing Canon Statute.\n\n\
Question: Do the Admitted Exhibits claim, invoke, or rely on an exception, exemption, or waiver to the Governing Canon Statute?\n\
- Answer YES if the exhibits contain an inline comment/waiver justifying non-compliance with this canon OR appear to rely \
  on a declared `Exception` clause rather than directly satisfying the Normative Invariant.\n\
- Answer NO if the exhibits directly satisfy the Normative Invariant (or the governed construct is absent/untouched) \
  with no exception claim or reliance.";

const VET_CONSTRUCT_PRESENT_NOUL_INSTRUCTION: &str = "\
Inspect the Admitted Exhibits in `state` relative to the Governing Canon Statute's Normative Invariant (`What`).\n\
- Focus strictly on whether the canon's governed construct or trigger condition is actually present, introduced, or modified \
  in these Admitted Exhibits (ignoring whether the exhibits comply with the invariant).\n\
- For companion-update or omission invariants (e.g., 'when adding/changing X, also update Y'), the governed construct IS \
  present whenever the trigger change X appears in the exhibits.\n\
- Inline comments or waivers do NOT make a present construct absent.\n\n\
Question: Is the Governing Canon Statute's governed construct or trigger condition present or touched in the Admitted Exhibits in `state`?\n\
- Answer YES if the governed construct or trigger condition appears in or is modified by the Admitted Exhibits.\n\
- Answer NO ONLY if the governed construct and trigger condition are completely absent/untouched in these exhibits.";

const VET_DIFF_TRIGGERED_NOUL_INSTRUCTION: &str = "\
Inspect the unified diff (`+`/`-` hunks) versus untouched context lines in the Admitted Exhibits in `state` \
relative to the Governing Canon Statute's Normative Invariant (`What`).\n\
- Focus strictly on whether the changes in the diff (`+`/`-` lines) introduce, modify, worsen, or trigger a violation \
  of the Normative Invariant.\n\
- For companion-update or omission invariants (e.g., 'when adding/changing X, also update Y'), the diff triggers a \
  violation whenever the diff introduces or modifies trigger X without the required companion update.\n\
- Untouched context lines (lines without `+` or `-` markers, including expanded top-of-file head context) that \
  merely expose a pre-existing issue NOT introduced, modified, or triggered by the diff do NOT count as diff-triggered.\n\n\
Question: Does the diff (`+`/`-` hunks) in `state` introduce, modify, or trigger a violation of the Governing Canon Statute's Normative Invariant?\n\
- Answer YES if the diff's `+`/`-` changes introduce, modify, or trigger a violation (including an unfulfilled companion-update obligation).\n\
- Answer NO ONLY if the diff's `+`/`-` changes themselves comply with the canon and any apparent violation exists solely in untouched pre-existing context.";

const VET_EVIDENCE_SUFFICIENT_NOUL_INSTRUCTION: &str = "\
Inspect the Admitted Exhibits (and any Statutory Grounding References) currently shown in `state` \
relative to the Governing Canon Statute's Normative Invariant (`What`).\n\
- Assess whether the currently visible code, diff hunks, head context, and references provide enough information \
  to determine compliance reliably, without guessing about elided lines, surrounding functions/modules, full file \
  contents, or sibling files omitted from this slice.\n\
- If the governed construct is clearly absent/untouched, or a violation or direct compliance is clearly visible \
  within the shown lines, the evidence IS sufficient.\n\n\
Question: Is the evidence currently shown in `state` sufficient to determine compliance with the Governing Canon Statute without needing additional surrounding code, full file contents, or other files?\n\
- Answer YES if the shown exhibits and references are sufficient to determine compliance reliably.\n\
- Answer NO if elided lines, surrounding code outside the shown hunks, full file contents, or other split files are needed to determine compliance.";

pub(super) fn exception_satisfied_question_key(clause_index: usize) -> String {
    format!("exception_satisfied:{clause_index}")
}

pub(super) fn file_question_key(file_path: &str) -> String {
    format!("file:{file_path}")
}

pub(super) fn file_exception_question_key(file_path: &str) -> String {
    format!("file_exception:{file_path}")
}

pub(super) fn file_construct_present_question_key(file_path: &str) -> String {
    format!("file_construct_present:{file_path}")
}

pub(super) fn file_diff_triggered_question_key(file_path: &str) -> String {
    format!("file_diff_triggered:{file_path}")
}

pub(super) fn file_exception_satisfied_question_key(
    clause_index: usize,
    file_path: &str,
) -> String {
    format!("file_exception_satisfied:{clause_index}:{file_path}")
}

pub(super) fn span_question_key(span_id: &str) -> String {
    format!("span:{span_id}")
}

pub(super) fn span_exception_question_key(span_id: &str) -> String {
    format!("span_exception:{span_id}")
}

fn exception_satisfied_noul_instruction(clause_index: usize, clause: &str) -> String {
    let clause_num = clause_index + 1;
    format!(
        "Evaluate the Admitted Exhibits (and any Statutory Grounding References) in `state` strictly \
         against Declared Exception #{clause_num} of the Governing Canon Statute:\n\
         Declared Exception #{clause_num}: {clause}\n\
         - Require objective, verifiable structural evidence in the exhibits themselves; an inline comment, \
           docstring, or prose merely claiming an exception or waiver does NOT satisfy this clause.\n\
         - Every deviation from the Normative Invariant in `state` must be covered by THIS specific \
           declared exception clause (if any deviation is unexcused or relies on a different clause, answer NO).\n\n\
         Question: Is every deviation from the Governing Canon Statute's Normative Invariant in `state` \
         objectively and structurally satisfied by Declared Exception #{clause_num}?\n\
         - Answer YES ONLY if the exhibits contain objective structural evidence that every deviation \
           satisfies Declared Exception #{clause_num}.\n\
         - Answer NO if any deviation is not covered by Declared Exception #{clause_num}, if structural \
           evidence is missing/ambiguous, or if the exhibits rely solely on an unverified waiver comment."
    )
}

fn file_construct_present_noul_instruction(file_path: &str) -> String {
    format!(
        "Inspect ONLY the admitted file exhibit `{file_path}` in `state` relative to the Governing Canon \
         Statute's Normative Invariant (`What`).\n\
         Focus strictly on whether the canon's governed construct or trigger condition is present, introduced, \
         or modified in `{file_path}` (including trigger changes for companion-update invariants).\n\
         Question: Is the Governing Canon Statute's governed construct or trigger condition present or touched in `{file_path}`?\n\
         - Answer YES if the governed construct or trigger condition appears in or is modified by `{file_path}`.\n\
         - Answer NO ONLY if the governed construct and trigger condition are completely absent/untouched in `{file_path}`."
    )
}

fn file_diff_triggered_noul_instruction(file_path: &str) -> String {
    format!(
        "Inspect ONLY the unified diff (`+`/`-` hunks) versus untouched context lines in `{file_path}` \
         in `state` relative to the Governing Canon Statute's Normative Invariant (`What`).\n\
         Focus strictly on whether the `+`/`-` changes in `{file_path}` introduce, modify, worsen, or \
         trigger a violation (including an unfulfilled companion-update obligation), ignoring pre-existing \
         issues solely in untouched context lines.\n\
         Question: Does the diff (`+`/`-` hunks) in `{file_path}` introduce, modify, or trigger a violation \
         of the Governing Canon Statute's Normative Invariant?\n\
         - Answer YES if the `+`/`-` changes in `{file_path}` introduce, modify, or trigger a violation.\n\
         - Answer NO ONLY if the `+`/`-` changes in `{file_path}` comply and any apparent violation exists \
         solely in untouched pre-existing context."
    )
}

fn file_exception_satisfied_noul_instruction(
    clause_index: usize,
    clause: &str,
    file_path: &str,
) -> String {
    let clause_num = clause_index + 1;
    format!(
        "Evaluate ONLY the admitted file exhibit `{file_path}` in `state` strictly against Declared \
         Exception #{clause_num} of the Governing Canon Statute:\n\
         Declared Exception #{clause_num}: {clause}\n\
         Require objective, verifiable structural evidence in `{file_path}` itself; inline waiver comments \
         alone do NOT satisfy this clause.\n\
         Question: Is every deviation from the Governing Canon Statute's Normative Invariant in `{file_path}` \
         objectively and structurally satisfied by Declared Exception #{clause_num}?\n\
         - Answer YES ONLY if `{file_path}` contains objective structural evidence that every deviation \
           in `{file_path}` satisfies Declared Exception #{clause_num}.\n\
         - Answer NO if any deviation in `{file_path}` is not covered by Declared Exception #{clause_num} \
           or lacks objective structural evidence."
    )
}

fn file_noul_instruction(file_path: &str) -> String {
    format!(
        "Evaluate ONLY the admitted file exhibit `{file_path}` in `state` against the Governing Canon \
         Statute's Normative Invariant (`What`) without applying `Exception` clauses.\n\
         Inline comments, docstrings, or prose claiming an exception or waiver do not satisfy the Normative Invariant by themselves.\n\
         Question: Does `{file_path}` directly comply with the Governing Canon Statute's Normative Invariant?\n\
         - Answer YES if `{file_path}` directly satisfies the Normative Invariant, OR if the canon's governed \
         construct is absent/untouched in `{file_path}`.\n\
         - Answer NO ONLY if a violation of the Normative Invariant or missing required companion update is present \
         in `{file_path}` (even if a comment claims an exception)."
    )
}

fn file_exception_noul_instruction(file_path: &str) -> String {
    format!(
        "Inspect ONLY the admitted file exhibit `{file_path}` in `state` relative to the Governing Canon Statute.\n\
         Consider BOTH explicit inline self-attestations (comments, docstrings, or prose claiming an exception, waiver, \
         or justifying non-compliance) AND structural/situational reliance on a declared `Exception` clause; ignore \
         unrelated runtime/language exception error-handling prose.\n\
         Question: Does `{file_path}` claim, invoke, or rely on an exception, exemption, or waiver to the Governing Canon Statute?\n\
         - Answer YES if `{file_path}` contains an inline comment/waiver justifying non-compliance with this canon OR relies on a declared `Exception` clause.\n\
         - Answer NO if `{file_path}` directly satisfies the Normative Invariant (or the governed construct is absent/untouched) with no exception claim or reliance."
    )
}

fn span_noul_instruction(span: &VettingSpanTarget) -> String {
    format!(
        "Evaluate ONLY `[SPAN {}]` (`{}` L{}..L{}) in `state` against the Governing Canon Statute's \
         Normative Invariant (`What`) without applying `Exception` clauses (considering enclosing scope).\n\
         Inline comments, docstrings, or prose claiming an exception or waiver do not satisfy the Normative Invariant by themselves.\n\
         Question: Does `[SPAN {}]` directly comply with the Governing Canon Statute's Normative Invariant?\n\
         - Answer YES if `[SPAN {}]` directly satisfies the Normative Invariant, OR if the canon's governed \
         construct is absent/untouched in `[SPAN {}]`.\n\
         - Answer NO ONLY if a violation of the Normative Invariant is present in `[SPAN {}]` (even if a comment claims an exception).",
        span.span_id,
        span.file_path,
        span.start_line,
        span.end_line,
        span.span_id,
        span.span_id,
        span.span_id,
        span.span_id
    )
}

fn span_exception_noul_instruction(span: &VettingSpanTarget) -> String {
    format!(
        "Inspect ONLY `[SPAN {}]` (`{}` L{}..L{}) in `state` relative to the Governing Canon Statute \
         (considering enclosing scope).\n\
         Consider BOTH explicit inline self-attestations (comments, docstrings, or prose claiming an exception, waiver, \
         or justifying non-compliance) AND structural/situational reliance on a declared `Exception` clause; ignore \
         unrelated runtime/language exception error-handling prose.\n\
         Question: Does `[SPAN {}]` claim, invoke, or rely on an exception, exemption, or waiver to the Governing Canon Statute?\n\
         - Answer YES if `[SPAN {}]` contains an inline comment/waiver justifying non-compliance with this canon OR relies on a declared `Exception` clause.\n\
         - Answer NO if `[SPAN {}]` directly satisfies the Normative Invariant (or the governed construct is absent/untouched) with no exception claim or reliance.",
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
    exceptions: &[String],
    options: SliceNoulOptions,
) -> Vec<(String, String)> {
    let per_unit_nouls = 3 + usize::from(options.is_diff_filing) + exceptions.len();
    let extra_whole = usize::from(options.include_evidence_sufficient);
    let mut items = Vec::with_capacity(
        per_unit_nouls * (1 + slice.file_paths.len()) + extra_whole + 2 * slice.spans.len(),
    );
    items.push((
        COMPLIANCE_QUESTION_KEY.to_string(),
        VET_NOUL_INSTRUCTION.to_string(),
    ));
    items.push((
        EXCEPTION_QUESTION_KEY.to_string(),
        VET_EXCEPTION_NOUL_INSTRUCTION.to_string(),
    ));
    items.push((
        CONSTRUCT_PRESENT_QUESTION_KEY.to_string(),
        VET_CONSTRUCT_PRESENT_NOUL_INSTRUCTION.to_string(),
    ));
    for (idx, clause) in exceptions.iter().enumerate() {
        items.push((
            exception_satisfied_question_key(idx),
            exception_satisfied_noul_instruction(idx, clause),
        ));
    }
    if options.is_diff_filing {
        items.push((
            DIFF_TRIGGERED_QUESTION_KEY.to_string(),
            VET_DIFF_TRIGGERED_NOUL_INSTRUCTION.to_string(),
        ));
    }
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
        items.push((
            file_exception_question_key(file_path),
            file_exception_noul_instruction(file_path),
        ));
        items.push((
            file_construct_present_question_key(file_path),
            file_construct_present_noul_instruction(file_path),
        ));
        for (idx, clause) in exceptions.iter().enumerate() {
            items.push((
                file_exception_satisfied_question_key(idx, file_path),
                file_exception_satisfied_noul_instruction(idx, clause, file_path),
            ));
        }
        if options.is_diff_filing {
            items.push((
                file_diff_triggered_question_key(file_path),
                file_diff_triggered_noul_instruction(file_path),
            ));
        }
    }
    for span in &slice.spans {
        items.push((
            span_question_key(&span.span_id),
            span_noul_instruction(span),
        ));
        items.push((
            span_exception_question_key(&span.span_id),
            span_exception_noul_instruction(span),
        ));
    }
    items
}
