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

//! Affirmative-polarity dual-noul prompt assembly for `trial`
//! (`docs/architecture/nodes/trial.md` §4.3).

use super::tiler::TrialSubSpan;
use std::collections::BTreeMap;

pub(super) const WHOLE_COMPLIANT_KEY: &str = "compliant";
pub(super) const WHOLE_VIOLATES_KEY: &str = "violates";

/// Builds the single-pass affirmative-polarity `Noul` question map for a `trial` slice:
/// - `compliant`: affirmative whole-slice compliance
/// - `violates`: affirmative whole-slice violation
/// - `span_violates:<span_id>`: affirmative per-span violation localization (when `include_spans`)
pub(super) fn build_trial_noul_questions(
    spans: &[TrialSubSpan],
    include_spans: bool,
) -> BTreeMap<String, String> {
    let mut questions = BTreeMap::new();

    questions.insert(
        WHOLE_COMPLIANT_KEY.to_string(),
        "Evaluate the Admitted Exhibits strictly against the Governing Canon Statute's \
         Normative Invariant (`What`).\n\
         Question: Do the Admitted Exhibits directly comply with the Governing Canon Statute's Normative Invariant?\n\
         - Answer YES if the exhibits directly satisfy the Normative Invariant.\n\
         - Answer NO if a concrete violation of the Normative Invariant is present."
            .to_string(),
    );

    questions.insert(
        WHOLE_VIOLATES_KEY.to_string(),
        "Evaluate the Admitted Exhibits strictly against the Governing Canon Statute's \
         Normative Invariant (`What`).\n\
         Question: Do the Admitted Exhibits contain a concrete violation of the Governing Canon Statute's Normative Invariant?\n\
         - Answer YES if a concrete violation of the Normative Invariant is clearly present.\n\
         - Answer NO if the exhibits comply or do not clearly violate the Normative Invariant."
            .to_string(),
    );

    if include_spans {
        for span in spans {
            questions.insert(
                format!("span_violates:{}", span.span_id),
                format!(
                    "Evaluate ONLY `[SPAN {}]` (`{}` L{}..L{}) against the Governing Canon Statute's \
                     Normative Invariant (`What`).\n\
                     Question: Does `[SPAN {}]` contain a concrete violation of the Normative Invariant?\n\
                     - Answer YES if `[SPAN {}]` clearly violates the Normative Invariant.\n\
                     - Answer NO if `[SPAN {}]` complies or does not clearly violate the Normative Invariant.",
                    span.span_id,
                    span.file_path,
                    span.start_line,
                    span.end_line,
                    span.span_id,
                    span.span_id,
                    span.span_id,
                ),
            );
        }
    }

    questions
}
