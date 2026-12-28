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
use super::trigger_occlusion::{entry_occludes, union_occludes};
use crate::canon::{FrontmatterKeySpan, SourceSpan};
use crate::caseload::{AnnotationLevel, CodeAnnotation};
use crate::policy::{
    ContentClass, ContentMatcher, FileTypeCatalog, PathPolicyEntry, PathPolicyEntryError,
    PolicyAction, SemanticClassCatalog, WorkspaceSemanticClassRegistry,
    parse_trigger_policy_entry_with_catalogs,
};

/// Validates `trigger-policy-chain:` syntax, scope containment, reachability, and adjacent same-polarity glob hygiene.
#[allow(
    clippy::too_many_arguments,
    reason = "Internal trigger-policy-chain linter threading scope, file-type and semantic-class catalogs, and output diagnostics"
)]
pub(crate) fn check_trigger_policy_chain(
    path: &str,
    scope: Option<&str>,
    entry: &FrontmatterKeySpan,
    catalog: &FileTypeCatalog,
    semantic_catalog: &SemanticClassCatalog,
    semantic_registry: Option<&WorkspaceSemanticClassRegistry>,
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
        match parse_trigger_policy_entry_with_catalogs(item, catalog, semantic_catalog) {
            Ok(parsed) => valid_entries.push((idx, parsed)),
            Err(err) => {
                let (rule_id, message) = map_entry_error(scope, semantic_registry, err);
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

    let reachable_entries =
        check_reachability_and_sentinels(path, entry, &valid_entries, catalog, out);
    check_adjacent_same_polarity_hygiene(path, entry, &reachable_entries, out);
}

fn check_reachability_and_sentinels<'a>(
    path: &str,
    entry: &FrontmatterKeySpan,
    valid_entries: &'a [(usize, PathPolicyEntry)],
    catalog: &FileTypeCatalog,
    out: &mut Vec<CodeAnnotation>,
) -> Vec<(usize, &'a PathPolicyEntry)> {
    let mut catch_all_seen: Option<&PathPolicyEntry> = None;
    let mut has_reachable_allow = false;
    let mut reachable_entries: Vec<(usize, &PathPolicyEntry)> = Vec::new();

    for &(idx, ref pe) in valid_entries {
        let span = item_or_value_span(entry, idx);
        if let Some(broad) = catch_all_seen {
            out.push(make_annotation(
                path,
                span,
                AnnotationLevel::Warning,
                "no-subsumed-globs",
                format!(
                    "Entry '{pe}' in 'trigger-policy-chain' is unreachable after earlier catch-all '{broad}'."
                ),
            ));
        } else if let Some((_, occluder)) = reachable_entries
            .iter()
            .find(|(_, earlier)| entry_occludes(earlier, pe, catalog))
        {
            out.push(make_annotation(
                path,
                span,
                AnnotationLevel::Warning,
                "no-subsumed-globs",
                format!(
                    "Entry '{pe}' in 'trigger-policy-chain' is occluded by earlier entry '{occluder}'."
                ),
            ));
        } else if union_occludes(&reachable_entries, pe, catalog) {
            out.push(make_annotation(
                path,
                span,
                AnnotationLevel::Warning,
                "no-subsumed-globs",
                format!(
                    "Entry '{pe}' in 'trigger-policy-chain' is occluded by the combined coverage of earlier entries."
                ),
            ));
        } else {
            let is_redundant_default =
                idx == 0 && pe.action == PolicyAction::Allow && pe.is_catch_all();
            if is_redundant_default {
                out.push(make_annotation(
                    path,
                    span,
                    AnnotationLevel::Warning,
                    "no-redundant-default-trigger-chain",
                    format!(
                        "Leading catch-all '{pe}' in 'trigger-policy-chain' is redundant because omitting 'trigger-policy-chain' already defaults to '[{{ allow: all }}]' (SPEC.md §4.2.3). Remove 'trigger-policy-chain' from frontmatter."
                    ),
                ));
            } else if is_bare_catch_all_glob(&pe.pattern) {
                out.push(make_annotation(
                    path,
                    span,
                    AnnotationLevel::Warning,
                    "prefer-all-sentinel",
                    format!(
                        "Prefer canonical 'all' sentinel over bare catch-all glob '{}' in 'trigger-policy-chain' (use '{}: all').",
                        pe.pattern,
                        pe.action.as_str()
                    ),
                ));
            }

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

    reachable_entries
}

type HygieneRunKey<'a> = (
    PolicyAction,
    Option<&'a [String]>,
    Option<&'a [String]>,
    Option<ContentClass>,
    Option<&'a ContentMatcher>,
    Option<&'a [String]>,
);

fn check_adjacent_same_polarity_hygiene(
    path: &str,
    entry: &FrontmatterKeySpan,
    reachable_entries: &[(usize, &PathPolicyEntry)],
    out: &mut Vec<CodeAnnotation>,
) {
    let mut run_key: Option<HygieneRunKey<'_>> = None;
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
        let current_key = (
            pe.action,
            pe.file_types.as_deref(),
            pe.match_shebang.as_deref(),
            pe.content_class,
            pe.content_matcher.as_ref(),
            pe.semantic_classes.as_deref(),
        );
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

fn map_entry_error(
    scope: Option<&str>,
    semantic_registry: Option<&WorkspaceSemanticClassRegistry>,
    err: PathPolicyEntryError,
) -> (&'static str, String) {
    let scope_rule = if scope.is_some() {
        "scope-containment"
    } else {
        "valid-trigger-policy-chain"
    };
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
                "Unrecognized key '{k}' in 'trigger-policy-chain' entry; only 'allow', 'deny', 'file-type', 'match-shebang', 'content-class', 'match-str', 'match-regex', and 'semantic-class' are permitted."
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
        PathPolicyEntryError::LeadingSlash(pat) => (
            scope_rule,
            format!(
                "Pattern '{pat}' in 'trigger-policy-chain' must be relative to its scope (leading '/' is forbidden)."
            ),
        ),
        PathPolicyEntryError::DirectoryTraversal(pat) => (
            scope_rule,
            format!(
                "Pattern '{pat}' in 'trigger-policy-chain' must not contain directory traversal ('../')."
            ),
        ),
        err @ PathPolicyEntryError::MisplacedModifierPrefix { .. } => (
            "valid-trigger-policy-chain",
            err.format_misplaced_modifier_trigger_hint()
                .unwrap_or_default(),
        ),
        PathPolicyEntryError::InvalidGlob { pattern, message } => (
            "glob-syntax",
            format!("Invalid glob pattern '{pattern}' in 'trigger-policy-chain': {message}."),
        ),
        other => map_rider_error(semantic_registry, other),
    }
}

fn map_semantic_class_error(
    semantic_registry: Option<&WorkspaceSemanticClassRegistry>,
    err: PathPolicyEntryError,
) -> (&'static str, String) {
    match err {
        PathPolicyEntryError::InvalidSemanticClassValue => (
            "valid-trigger-policy-chain",
            "Modifier 'semantic-class' in 'trigger-policy-chain' must be a canonical '<axis>:<slug>' string or non-empty list of slug strings."
                .to_string(),
        ),
        PathPolicyEntryError::EmptySemanticClass => (
            "valid-trigger-policy-chain",
            "Modifier 'semantic-class' in 'trigger-policy-chain' must not be empty or contain empty slugs."
                .to_string(),
        ),
        PathPolicyEntryError::UnknownSemanticClass { slug, suggestion } => {
            let scope_note = semantic_registry
                .and_then(|reg| reg.defining_files_for_slug(&slug))
                .filter(|files| !files.is_empty())
                .map(|files| {
                    let joined = files
                        .iter()
                        .map(|p| format!("'{}'", p.display()))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!(" Note: '{slug}' is defined in {joined}, which is not visible from this scope.")
                })
                .unwrap_or_default();
            let hint = match suggestion {
                Some(s) => format!(" Did you mean '{s}'?"),
                None if scope_note.is_empty() => {
                    " See SPEC.md §4.2.3, canons/semantic-classes.yaml, or <scope>/.canons/semantic-classes.yaml for canonical semantic-class slugs.".to_string()
                }
                None => String::new(),
            };
            (
                "valid-trigger-policy-chain",
                format!(
                    "Unknown semantic-class '{slug}' in 'trigger-policy-chain'.{hint}{scope_note}"
                ),
            )
        }
        PathPolicyEntryError::UnsatisfiableBinarySemanticClass => (
            "valid-trigger-policy-chain",
            "Combining 'content-class: binary' with 'semantic-class' in 'trigger-policy-chain' is statically unsatisfiable because semantic classification only evaluates text exhibits."
                .to_string(),
        ),
        PathPolicyEntryError::SemanticClassForbiddenInFileTypes => (
            "valid-trigger-policy-chain",
            "Modifier 'semantic-class' is prohibited inside 'file-types.yaml' catalogs; 'file-type:' rules must remain offline and deterministic."
                .to_string(),
        ),
        _ => ("valid-trigger-policy-chain", "Invalid 'semantic-class' modifier.".to_string()),
    }
}

fn map_rider_error(
    semantic_registry: Option<&WorkspaceSemanticClassRegistry>,
    err: PathPolicyEntryError,
) -> (&'static str, String) {
    match err {
        PathPolicyEntryError::InvalidFileTypeType => (
            "valid-trigger-policy-chain",
            "Qualifier 'file-type' in 'trigger-policy-chain' must be a canonical slug string or non-empty list of slug strings."
                .to_string(),
        ),
        PathPolicyEntryError::EmptyFileType => (
            "valid-trigger-policy-chain",
            "Qualifier 'file-type' in 'trigger-policy-chain' must not be empty or contain empty slugs."
                .to_string(),
        ),
        PathPolicyEntryError::UnknownFileType { slug, suggestion } => {
            let lower = slug.to_ascii_lowercase();
            let hint = if matches!(lower.as_str(), "text" | "binary") {
                format!(" Use 'content-class: {lower}' instead of 'file-type: {lower}'.")
            } else {
                match suggestion {
                    Some(s) => format!(" Did you mean '{s}'?"),
                    None => " See SPEC.md §4.2.3 for canonical file-type slugs.".to_string(),
                }
            };
            (
                "valid-trigger-policy-chain",
                format!("Unknown file-type '{slug}' in 'trigger-policy-chain'.{hint}"),
            )
        }
        PathPolicyEntryError::InvalidMatchShebangType => (
            "valid-trigger-policy-chain",
            "Modifier 'match-shebang' in 'trigger-policy-chain' must be a non-empty interpreter string, '*', or a non-empty list of interpreter strings."
                .to_string(),
        ),
        PathPolicyEntryError::EmptyMatchShebang => (
            "valid-trigger-policy-chain",
            "Modifier 'match-shebang' in 'trigger-policy-chain' must not be empty or contain empty interpreter names."
                .to_string(),
        ),
        PathPolicyEntryError::InvalidMatchShebangValue { value } => (
            "valid-trigger-policy-chain",
            format!(
                "Invalid 'match-shebang' value '{value}' in 'trigger-policy-chain'; specify an interpreter basename such as 'python' or 'bash' (or '*'), not a path or arguments."
            ),
        ),
        PathPolicyEntryError::InvalidContentClassType => (
            "valid-trigger-policy-chain",
            "Modifier 'content-class' in 'trigger-policy-chain' must be a string ('text' or 'binary')."
                .to_string(),
        ),
        PathPolicyEntryError::InvalidContentClass { value } => {
            let hint = match value.to_ascii_lowercase().as_str() {
                "text" => " Did you mean 'text'?",
                "binary" => " Did you mean 'binary'?",
                _ => " Expected 'text' or 'binary'.",
            };
            (
                "valid-trigger-policy-chain",
                format!("Invalid 'content-class' value '{value}' in 'trigger-policy-chain'.{hint}"),
            )
        }
        PathPolicyEntryError::InvalidSemanticClassValue
        | PathPolicyEntryError::EmptySemanticClass
        | PathPolicyEntryError::UnknownSemanticClass { .. }
        | PathPolicyEntryError::UnsatisfiableBinarySemanticClass
        | PathPolicyEntryError::SemanticClassForbiddenInFileTypes => {
            map_semantic_class_error(semantic_registry, err)
        }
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
        _ => (
            "valid-trigger-policy-chain",
            "Invalid 'trigger-policy-chain' entry.".to_string(),
        ),
    }
}

/// Returns `true` when `pattern` is a bare catch-all glob (`"**"` or `"**/*"`, with optional
/// leading `"./"`) that should be written using the canonical `"all"` sentinel.
pub(crate) fn is_bare_catch_all_glob(pattern: &str) -> bool {
    let trimmed = pattern.trim().trim_start_matches("./");
    matches!(trimmed, "**" | "**/*")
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

#[cfg(test)]
mod tests {
    use crate::canon::ParseCanonOptions;
    use crate::policy::FileTypeCatalog;
    use crate::validate::{lint_canon_source, lint_canon_source_with_catalog};

    fn warning_titles(raw: &str) -> Vec<String> {
        let opts = ParseCanonOptions::with_source_ref(".canons/items-must-hold.canon.md");
        lint_canon_source(raw, &opts)
            .diagnostics
            .into_iter()
            .filter_map(|d| d.title)
            .collect()
    }

    mod catch_all_and_occlusion {
        use super::*;

        #[test]
        fn test_leading_unqualified_catch_all_warns_redundant_default_only() {
            for pat in ["all", "\"**\"", "\"**/*\""] {
                let raw = format!(
                    "---\ntrigger-policy-chain:\n  - allow: {pat}\n---\nItems MUST stay clean.\n"
                );
                let titles = warning_titles(&raw);
                assert_eq!(
                    titles,
                    vec!["no-redundant-default-trigger-chain"],
                    "pattern={pat}"
                );
            }
        }

        #[test]
        fn test_qualified_catch_all_not_redundant_and_checks_all_sentinel() {
            let bare_glob = "\
---
trigger-policy-chain:
  - allow: \"**\"
    match-str: \"eval(\"
---
Code MUST avoid eval.
";
            assert_eq!(warning_titles(bare_glob), vec!["prefer-all-sentinel"]);

            let canonical_all = "\
---
trigger-policy-chain:
  - allow: all
    match-str: \"eval(\"
---
Code MUST avoid eval.
";
            assert!(warning_titles(canonical_all).is_empty());
        }

        #[test]
        fn test_trailing_catch_all_after_deny_prefers_all_sentinel() {
            let bare_glob = "\
---
trigger-policy-chain:
  - deny: \"vendor/**\"
  - allow: \"**/*\"
---
Code MUST stay clean.
";
            assert_eq!(warning_titles(bare_glob), vec!["prefer-all-sentinel"]);

            let canonical_all = "\
---
trigger-policy-chain:
  - deny: \"vendor/**\"
  - allow: all
---
Code MUST stay clean.
";
            assert!(warning_titles(canonical_all).is_empty());
        }

        #[test]
        fn test_file_type_validation_suggestions_and_occlusion() {
            let unknown_alias = "\
---
trigger-policy-chain:
  - allow: all
    file-type: ts
---
Code MUST stay clean.
";
            let opts = ParseCanonOptions::with_source_ref(".canons/items-must-hold.canon.md");
            let diags = lint_canon_source(unknown_alias, &opts).diagnostics;
            assert_eq!(diags.len(), 1);
            assert_eq!(
                diags[0].title.as_deref(),
                Some("valid-trigger-policy-chain")
            );
            assert!(diags[0].message.contains("Did you mean 'typescript'?"));

            // Qualified catch-all with file-type is NOT redundant
            let valid_ft = "\
---
trigger-policy-chain:
  - allow: all
    file-type: programming
---
Code MUST stay clean.
";
            assert!(warning_titles(valid_ft).is_empty());

            // Tag hierarchy occlusion: programming before go
            let occluded_tag = "\
---
trigger-policy-chain:
  - allow: all
    file-type: programming
  - allow: all
    file-type: go
    match-str: \"//\"
---
Code MUST stay clean.
";
            assert_eq!(warning_titles(occluded_tag), vec!["no-subsumed-globs"]);

            // Extension-glob occlusion: programming before **/*.rs
            let occluded_glob = "\
---
trigger-policy-chain:
  - allow: all
    file-type: programming
  - allow: \"**/*.rs\"
---
Code MUST stay clean.
";
            assert_eq!(warning_titles(occluded_glob), vec!["no-subsumed-globs"]);

            // Ordered correctly (go + match-str before programming + match-str) has zero warnings
            let ordered_ok = "\
---
trigger-policy-chain:
  - allow: all
    file-type: go
    match-str: \"//\"
  - allow: all
    file-type: programming
    match-str: [\"///\", \"/**\"]
---
Code MUST stay clean.
";
            assert!(warning_titles(ordered_ok).is_empty());
        }

        #[test]
        fn test_catalog_driven_glob_occlusion_for_literals_rules_and_braces() {
            let chain_doc = |earlier_ft: &str, later_glob: &str| {
                format!(
                    "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: {earlier_ft}\n  - allow: \"{later_glob}\"\n---\nCode MUST stay clean.\n"
                )
            };

            for (earlier_ft, later_glob) in [
                ("ci-config", ".gitlab-ci.yml"),
                ("data", ".gitlab-ci.yml"),
                ("ci-config", "Jenkinsfile"),
                ("programming", "Jenkinsfile"),
                ("ci-config", "**/Jenkinsfile"),
                ("ci-config", "services/**/Jenkinsfile"),
                ("programming", "**/Jenkinsfile"),
                ("ci-config", ".github/workflows/*.{yml,yaml}"),
                ("programming", "src/**/*.{rs,py}"),
            ] {
                assert_eq!(
                    warning_titles(&chain_doc(earlier_ft, later_glob)),
                    vec!["no-subsumed-globs"],
                    "expected `{earlier_ft}` to occlude `{later_glob}`"
                );
            }

            for (earlier_ft, later_glob) in [
                ("ci-config", ".github/workflows/**"),
                ("rust", "src/**/*.{rs,py}"),
            ] {
                assert!(
                    warning_titles(&chain_doc(earlier_ft, later_glob)).is_empty(),
                    "did not expect `{earlier_ft}` to occlude `{later_glob}`"
                );
            }

            // Custom catalog slug derives occlusion generically without code changes.
            let custom =
                FileTypeCatalog::parse("file-types:\n  canon:\n    - allow: \"**/*.canon.md\"\n")
                    .expect("valid custom catalog");
            let opts = ParseCanonOptions::with_source_ref(".canons/items-must-hold.canon.md");
            let custom_titles = |later_glob: &str| -> Vec<String> {
                lint_canon_source_with_catalog(&chain_doc("canon", later_glob), &opts, &custom)
                    .diagnostics
                    .into_iter()
                    .filter_map(|d| d.title)
                    .collect()
            };
            for occluded in [
                "**/*.canon.md",
                "canons/**/*.canon.md",
                ".canons/rule.canon.md",
            ] {
                assert_eq!(
                    custom_titles(occluded),
                    vec!["no-subsumed-globs"],
                    "expected custom `canon` slug to occlude `{occluded}`"
                );
            }
            assert!(custom_titles("**/*.md").is_empty());
        }
    }

    mod misplaced_modifier_prefixes {
        use super::*;

        #[test]
        fn test_misplaced_modifier_prefixes_rejected_with_remediation_hints() {
            let cases = [
                (
                    "allow",
                    "file-type:rust",
                    "Use 'allow: all' with sibling 'file-type: rust' instead",
                ),
                (
                    "deny",
                    "File-Type: rust",
                    "Use 'deny: all' with sibling 'file-type: rust' instead",
                ),
                (
                    "allow",
                    "semantic-class:doc:readme",
                    "Use 'allow: all' with sibling 'semantic-class: doc:readme' instead",
                ),
                (
                    "allow",
                    "content-class:text",
                    "Use 'allow: all' with sibling 'content-class: text' instead",
                ),
                (
                    "deny",
                    "match-str:@generated",
                    "Use 'deny: all' with sibling 'match-str: @generated' instead",
                ),
                (
                    "allow",
                    "match-regex:^#!/",
                    "Use 'allow: all' with sibling 'match-regex: ^#!/' instead",
                ),
                (
                    "deny",
                    "match-re:^TODO",
                    "Use 'deny: all' with sibling 'match-regex: ^TODO' instead",
                ),
                (
                    "allow",
                    "match-shebang:python",
                    "Use 'allow: all' with sibling 'match-shebang: python' instead",
                ),
            ];

            let opts = ParseCanonOptions::with_source_ref(".canons/items-must-hold.canon.md");
            for (action, selector, expected_hint) in cases {
                let raw = format!(
                    "---\ntrigger-policy-chain:\n  - {action}: \"{selector}\"\n---\nCode MUST stay clean.\n"
                );
                let diags = lint_canon_source(&raw, &opts).diagnostics;
                assert_eq!(diags.len(), 1, "expected 1 error for {action}: {selector}");
                assert_eq!(
                    diags[0].annotation_level,
                    crate::caseload::AnnotationLevel::Failure
                );
                assert_eq!(
                    diags[0].title.as_deref(),
                    Some("valid-trigger-policy-chain")
                );
                assert!(
                    diags[0].message.contains(expected_hint),
                    "unexpected message for {action}: {selector}: {}",
                    diags[0].message
                );
            }
        }
    }
}
