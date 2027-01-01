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

//! Discriminative `Noul` question keys and prompt templates for `dismiss`
//! (`docs/architecture/nodes/dismiss.md` §4.3).

use crate::vet::slices::VettingExhibitSlice;

pub(super) const CONSTRUCT_PRESENT_QUESTION_KEY: &str = "governed_construct_present";
pub(super) const DIFF_TRIGGERED_QUESTION_KEY: &str = "construct_affected_by_diff";
pub(super) const CLAIMS_EXCEPTION_QUESTION_KEY: &str = "claims_exception";

const CONSTRUCT_PRESENT_NOUL_INSTRUCTION: &str = "\
Inspect the Admitted Exhibits in `state` relative to the Governing Canon Statute's Normative Invariant (`What`).\n\
- Focus strictly on whether the canon's governed construct or trigger condition is actually present, introduced, or modified \
  in these Admitted Exhibits (ignoring whether the exhibits comply with the invariant).\n\
- For companion-update or omission invariants (e.g., 'when adding/changing X, also update Y'), the governed construct IS \
  present whenever the trigger change X appears in the exhibits.\n\
- Inline comments or waivers do NOT make a present construct absent.\n\n\
Question: Is the Governing Canon Statute's governed construct or trigger condition present or touched in the Admitted Exhibits in `state`?\n\
- Answer YES if the governed construct or trigger condition appears in or is modified by the Admitted Exhibits.\n\
- Answer NO ONLY if the governed construct and trigger condition are completely absent/untouched in these exhibits.";

const DIFF_TRIGGERED_NOUL_INSTRUCTION: &str = "\
Inspect the added (`+`) and removed (`-`) diff lines versus untouched context lines in `state` relative to the \
Governing Canon Statute's Normative Invariant (`What`).\n\
- Focus strictly on whether any `+` or `-` line adds, modifies, removes, or directly touches the code, documentation, \
  or subject matter governed by this canon (ignoring whether the diff complies with or violates the invariant).\n\
- For companion-update or omission invariants (e.g., 'when adding/changing X, also update Y'), the governed construct IS \
  affected whenever a `+` or `-` line adds or modifies X.\n\
- Untouched context lines (lines without `+` or `-` markers) are pre-existing and do NOT count as diff-affected.\n\n\
Question: Do the added (`+`) or removed (`-`) diff lines add, modify, remove, or directly touch the code, documentation, \
or subject matter governed by the Governing Canon Statute?\n\
- Answer YES if any `+` or `-` line adds, modifies, removes, or touches the governed construct or subject matter \
  (even if the diff is completely compliant).\n\
- Answer NO ONLY if the governed construct or subject matter appears solely in untouched pre-existing context lines \
  (or is absent).";

const CLAIMS_EXCEPTION_NOUL_INSTRUCTION: &str = "\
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

pub(super) fn exception_claimed_question_key(clause_index: usize) -> String {
    format!("exception_claimed:{clause_index}")
}

pub(super) fn exception_satisfied_question_key(clause_index: usize) -> String {
    format!("exception_satisfied:{clause_index}")
}

pub(super) fn file_construct_present_question_key(file_path: &str) -> String {
    format!("file_construct_present:{file_path}")
}

pub(super) fn file_diff_triggered_question_key(file_path: &str) -> String {
    format!("file_construct_affected_by_diff:{file_path}")
}

pub(super) fn file_claims_exception_question_key(file_path: &str) -> String {
    format!("file_claims_exception:{file_path}")
}

pub(super) fn file_exception_claimed_question_key(clause_index: usize, file_path: &str) -> String {
    format!("file_exception_claimed:{clause_index}:{file_path}")
}

pub(super) fn file_exception_satisfied_question_key(
    clause_index: usize,
    file_path: &str,
) -> String {
    format!("file_exception_satisfied:{clause_index}:{file_path}")
}

fn exception_claimed_noul_instruction(clause_index: usize, clause: &str) -> String {
    let clause_num = clause_index + 1;
    format!(
        "Inspect the Admitted Exhibits in `state` relative to Declared Exception #{clause_num} of the Governing Canon Statute:\n\
         Declared Exception #{clause_num}: {clause}\n\
         - Consider both explicit inline comments/waivers invoking this exception and structural/situational reliance on this exception.\n\n\
         Question: Do the Admitted Exhibits in `state` claim, invoke, or rely on Declared Exception #{clause_num}?\n\
         - Answer YES if the exhibits claim, invoke, or rely on Declared Exception #{clause_num}.\n\
         - Answer NO if the exhibits do not claim or rely on Declared Exception #{clause_num}."
    )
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
        "Inspect ONLY the added (`+`) and removed (`-`) diff lines versus untouched context lines in `{file_path}` \
         in `state` relative to the Governing Canon Statute's Normative Invariant (`What`).\n\
         - Focus strictly on whether any `+` or `-` line in `{file_path}` adds, modifies, removes, or directly touches \
           the code, documentation, or subject matter governed by this canon (ignoring whether the diff complies with \
           or violates the invariant, and including companion-update antecedents).\n\
         - Untouched context lines (lines without `+` or `-` markers) are pre-existing and do NOT count as diff-affected.\n\
         Question: Do the added (`+`) or removed (`-`) diff lines in `{file_path}` add, modify, remove, or directly touch \
         the code, documentation, or subject matter governed by the Governing Canon Statute?\n\
         - Answer YES if any `+` or `-` line in `{file_path}` adds, modifies, removes, or touches the governed construct \
           or subject matter (even if the diff is completely compliant).\n\
         - Answer NO ONLY if the governed construct or subject matter appears solely in untouched pre-existing context \
           lines in `{file_path}` (or is absent)."
    )
}

fn file_claims_exception_noul_instruction(file_path: &str) -> String {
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

#[derive(Clone, Copy)]
struct FileExceptionClauseTarget<'a> {
    clause_index: usize,
    clause: &'a str,
    file_path: &'a str,
}

fn file_exception_claimed_noul_instruction(target: FileExceptionClauseTarget<'_>) -> String {
    let clause_num = target.clause_index + 1;
    let clause = target.clause;
    let file_path = target.file_path;
    format!(
        "Inspect ONLY the admitted file exhibit `{file_path}` in `state` relative to Declared Exception #{clause_num} of the Governing Canon Statute:\n\
         Declared Exception #{clause_num}: {clause}\n\
         Question: Does `{file_path}` claim, invoke, or rely on Declared Exception #{clause_num}?\n\
         - Answer YES if `{file_path}` claims, invokes, or relies on Declared Exception #{clause_num}.\n\
         - Answer NO if `{file_path}` does not claim or rely on Declared Exception #{clause_num}."
    )
}

fn file_exception_satisfied_noul_instruction(target: FileExceptionClauseTarget<'_>) -> String {
    let clause_num = target.clause_index + 1;
    let clause = target.clause;
    let file_path = target.file_path;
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

pub(super) fn build_dismiss_noul_items(
    slice: &VettingExhibitSlice,
    exceptions: &[String],
    is_diff_filing: bool,
) -> Vec<(String, String)> {
    let per_unit = 2 + usize::from(is_diff_filing) + 2 * exceptions.len();
    let mut items = Vec::with_capacity(per_unit * (1 + slice.file_paths.len()));
    items.push((
        CONSTRUCT_PRESENT_QUESTION_KEY.to_string(),
        CONSTRUCT_PRESENT_NOUL_INSTRUCTION.to_string(),
    ));
    items.push((
        CLAIMS_EXCEPTION_QUESTION_KEY.to_string(),
        CLAIMS_EXCEPTION_NOUL_INSTRUCTION.to_string(),
    ));
    if is_diff_filing {
        items.push((
            DIFF_TRIGGERED_QUESTION_KEY.to_string(),
            DIFF_TRIGGERED_NOUL_INSTRUCTION.to_string(),
        ));
    }
    for (idx, clause) in exceptions.iter().enumerate() {
        items.push((
            exception_claimed_question_key(idx),
            exception_claimed_noul_instruction(idx, clause),
        ));
        items.push((
            exception_satisfied_question_key(idx),
            exception_satisfied_noul_instruction(idx, clause),
        ));
    }
    for file_path in &slice.file_paths {
        items.push((
            file_construct_present_question_key(file_path),
            file_construct_present_noul_instruction(file_path),
        ));
        items.push((
            file_claims_exception_question_key(file_path),
            file_claims_exception_noul_instruction(file_path),
        ));
        if is_diff_filing {
            items.push((
                file_diff_triggered_question_key(file_path),
                file_diff_triggered_noul_instruction(file_path),
            ));
        }
        for (idx, clause) in exceptions.iter().enumerate() {
            let target = FileExceptionClauseTarget {
                clause_index: idx,
                clause,
                file_path,
            };
            items.push((
                file_exception_claimed_question_key(idx, file_path),
                file_exception_claimed_noul_instruction(target),
            ));
            items.push((
                file_exception_satisfied_question_key(idx, file_path),
                file_exception_satisfied_noul_instruction(target),
            ));
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_slice(file_paths: &[&str]) -> VettingExhibitSlice {
        VettingExhibitSlice {
            state: "diff".to_string(),
            file_paths: file_paths.iter().map(|p| (*p).to_string()).collect(),
            spans: Vec::new(),
        }
    }

    mod diff_triggered_prompts {
        use super::*;

        #[test]
        fn test_diff_filing_emits_governed_construct_scoped_diff_triggered_prompts() {
            let slice = sample_slice(&["AGENTS.md"]);
            let items = build_dismiss_noul_items(&slice, &[], true);

            let whole = items
                .iter()
                .find(|(k, _)| k == DIFF_TRIGGERED_QUESTION_KEY)
                .map(|(_, v)| v.as_str())
                .expect("diff_triggered noul emitted for diff filing");
            let file = items
                .iter()
                .find(|(k, _)| k == &file_diff_triggered_question_key("AGENTS.md"))
                .map(|(_, v)| v.as_str())
                .expect("file_diff_triggered noul emitted for diff filing");

            for prompt in [whole, file] {
                assert!(prompt.contains("governed construct or subject matter"));
                assert!(prompt.contains("even if the diff is completely compliant"));
                assert!(!prompt.contains("Assuming a violation"));
            }
        }

        #[test]
        fn test_non_diff_filing_omits_diff_triggered_prompts() {
            let slice = sample_slice(&["AGENTS.md"]);
            let items = build_dismiss_noul_items(&slice, &[], false);

            assert!(!items.iter().any(|(k, _)| k == DIFF_TRIGGERED_QUESTION_KEY
                || k.starts_with("file_construct_affected_by_diff:")));
        }
    }
}
