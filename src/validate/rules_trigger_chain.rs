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

//! Static frontmatter lint rules for `trigger-policy-chain:` (`SPEC.md` §4.2.3).

use super::rules_globs::check_glob_list_hygiene;
use crate::canon::{FrontmatterKeySpan, SourceSpan};
use crate::caseload::{AnnotationLevel, CodeAnnotation};
use crate::policy::{
    ContentMatcher, PathPolicyEntry, PathPolicyEntryError, PolicyAction, parse_trigger_policy_entry,
};

/// Validates `trigger-policy-chain:` syntax, scope containment, reachability, and adjacent same-polarity glob hygiene.
pub(crate) fn check_trigger_policy_chain(
    path: &str,
    scope: Option<&str>,
    entry: &FrontmatterKeySpan,
    out: &mut Vec<CodeAnnotation>,
) {
    if entry.key != "trigger-policy-chain" {
        return;
    }

    let serde_yaml::Value::Sequence(seq) = &entry.raw_value else {
        out.push(make_annotation(
            path,
            entry.value_span,
            AnnotationLevel::Failure,
            "valid-trigger-policy-chain",
            "Frontmatter property 'trigger-policy-chain' must be a non-empty list of '- allow:' / '- deny:' mappings.".to_string(),
        ));
        return;
    };

    if seq.is_empty() {
        out.push(make_annotation(
            path,
            entry.value_span,
            AnnotationLevel::Failure,
            "valid-trigger-policy-chain",
            "Frontmatter property 'trigger-policy-chain' must not be empty; omit it to match all files.".to_string(),
        ));
        return;
    }

    let mut valid_entries: Vec<(usize, PathPolicyEntry)> = Vec::new();
    for (idx, item) in seq.iter().enumerate() {
        let span = item_or_value_span(entry, idx);
        match parse_trigger_policy_entry(item) {
            Ok(parsed) => valid_entries.push((idx, parsed)),
            Err(err) => {
                let (rule_id, message) = map_entry_error(scope, err);
                out.push(make_annotation(
                    path,
                    span,
                    AnnotationLevel::Failure,
                    rule_id,
                    message,
                ));
            }
        }
    }

    if valid_entries.is_empty() {
        return;
    }

    let mut catch_all_seen: Option<&PathPolicyEntry> = None;
    let mut has_reachable_allow = false;
    let mut reachable_entries: Vec<(usize, &PathPolicyEntry)> = Vec::new();

    for &(idx, ref pe) in &valid_entries {
        if let Some(broad) = catch_all_seen {
            let span = item_or_value_span(entry, idx);
            out.push(make_annotation(
                path,
                span,
                AnnotationLevel::Warning,
                "no-subsumed-globs",
                format!(
                    "Entry '{pe}' in 'trigger-policy-chain' is unreachable after earlier catch-all '{broad}'."
                ),
            ));
        } else {
            if pe.action == PolicyAction::Allow {
                has_reachable_allow = true;
            }
            reachable_entries.push((idx, pe));
            if pe.is_catch_all() {
                catch_all_seen = Some(pe);
            }
        }
    }

    if !has_reachable_allow {
        out.push(make_annotation(
            path,
            entry.value_span,
            AnnotationLevel::Failure,
            "valid-trigger-policy-chain",
            "Frontmatter 'trigger-policy-chain' has no reachable 'allow' entry and can never activate this canon.".to_string(),
        ));
    }

    check_adjacent_same_polarity_hygiene(path, entry, &reachable_entries, out);
}

fn check_adjacent_same_polarity_hygiene(
    path: &str,
    entry: &FrontmatterKeySpan,
    reachable_entries: &[(usize, &PathPolicyEntry)],
    out: &mut Vec<CodeAnnotation>,
) {
    let mut run_key: Option<(PolicyAction, Option<&ContentMatcher>)> = None;
    let mut run_patterns: Vec<(usize, &str)> = Vec::new();

    for &(idx, pe) in reachable_entries {
        if pe.is_all() {
            if run_patterns.len() >= 2 {
                check_glob_list_hygiene(path, entry, &run_patterns, out);
            }
            run_patterns.clear();
            run_key = None;
            continue;
        }
        let current_key = (pe.action, pe.content_matcher.as_ref());
        if run_key == Some(current_key) {
            run_patterns.push((idx, pe.pattern.as_str()));
        } else {
            if run_patterns.len() >= 2 {
                check_glob_list_hygiene(path, entry, &run_patterns, out);
            }
            run_key = Some(current_key);
            run_patterns.clear();
            run_patterns.push((idx, pe.pattern.as_str()));
        }
    }
    if run_patterns.len() >= 2 {
        check_glob_list_hygiene(path, entry, &run_patterns, out);
    }
}

fn map_entry_error(scope: Option<&str>, err: PathPolicyEntryError) -> (&'static str, String) {
    match err {
        PathPolicyEntryError::NotMapping => (
            "valid-trigger-policy-chain",
            "Each 'trigger-policy-chain' entry must be a YAML mapping specifying 'allow' or 'deny'."
                .to_string(),
        ),
        PathPolicyEntryError::NonStringKey => (
            "valid-trigger-policy-chain",
            "Keys in 'trigger-policy-chain' entries must be strings.".to_string(),
        ),
        PathPolicyEntryError::UnknownKey(k) => (
            "valid-trigger-policy-chain",
            format!(
                "Unrecognized key '{k}' in 'trigger-policy-chain' entry; only 'allow', 'deny', 'match-str', and 'match-regex' are permitted."
            ),
        ),
        PathPolicyEntryError::BothAllowAndDeny => (
            "valid-trigger-policy-chain",
            "'trigger-policy-chain' entry cannot specify both 'allow' and 'deny'.".to_string(),
        ),
        PathPolicyEntryError::MissingAction => (
            "valid-trigger-policy-chain",
            "'trigger-policy-chain' entry must specify either 'allow' or 'deny'.".to_string(),
        ),
        PathPolicyEntryError::NonStringPattern => (
            "valid-trigger-policy-chain",
            "'trigger-policy-chain' entry selector must be a non-empty string.".to_string(),
        ),
        PathPolicyEntryError::EmptyPattern => (
            "valid-trigger-policy-chain",
            "'trigger-policy-chain' entry selector must not be empty.".to_string(),
        ),
        PathPolicyEntryError::LeadingSlash(pat) => {
            let rule = if scope.is_some() {
                "scope-containment"
            } else {
                "valid-trigger-policy-chain"
            };
            (
                rule,
                format!(
                    "Pattern '{pat}' in 'trigger-policy-chain' must be relative to its scope (leading '/' is forbidden)."
                ),
            )
        }
        PathPolicyEntryError::DirectoryTraversal(pat) => {
            let rule = if scope.is_some() {
                "scope-containment"
            } else {
                "valid-trigger-policy-chain"
            };
            (
                rule,
                format!(
                    "Pattern '{pat}' in 'trigger-policy-chain' must not contain directory traversal ('../')."
                ),
            )
        }
        PathPolicyEntryError::InvalidGlob { pattern, message } => (
            "glob-syntax",
            format!("Invalid glob pattern '{pattern}' in 'trigger-policy-chain': {message}."),
        ),
        PathPolicyEntryError::BothMatchStrAndMatchRegex => (
            "valid-trigger-policy-chain",
            "'trigger-policy-chain' entry cannot specify both 'match-str' and 'match-regex'; choose one content rider."
                .to_string(),
        ),
        PathPolicyEntryError::InvalidContentMatcherType { key } => (
            "valid-trigger-policy-chain",
            format!(
                "Rider '{key}' in 'trigger-policy-chain' must be a non-empty string or a non-empty list of non-empty strings."
            ),
        ),
        PathPolicyEntryError::EmptyContentMatcher { key } => (
            "valid-trigger-policy-chain",
            format!("Rider '{key}' in 'trigger-policy-chain' must not be empty or contain empty patterns."),
        ),
        PathPolicyEntryError::InvalidRegex { pattern, message } => (
            "regex-syntax",
            format!("Invalid regex pattern '{pattern}' in 'trigger-policy-chain': {message}."),
        ),
    }
}

fn item_or_value_span(entry: &FrontmatterKeySpan, index: usize) -> SourceSpan {
    entry
        .item_spans
        .get(index)
        .copied()
        .unwrap_or(entry.value_span)
}

fn make_annotation(
    path: &str,
    span: SourceSpan,
    level: AnnotationLevel,
    title: &str,
    message: String,
) -> CodeAnnotation {
    CodeAnnotation {
        path: path.to_string(),
        start_line: span.start_line,
        end_line: span.end_line,
        start_column: Some(span.start_column),
        end_column: Some(span.end_column),
        annotation_level: level,
        message,
        title: Some(title.to_string()),
    }
}
