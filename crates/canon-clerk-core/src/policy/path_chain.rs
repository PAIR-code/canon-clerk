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

//! Shared ordered `allow`/`deny` path policy chain primitives (`SPEC.md` §4.2.3, §7.2).
//!
//! Powers both workspace `survey-context-chain:` rules in `.canons/policy-chains.yaml`
//! and per-canon `trigger-policy-chain:` frontmatter rules.

use super::content_matcher::{CompiledContentMatcher, ContentMatcher};
use super::leaf_modifiers::ContentClass;
pub use super::path_chain_eval::{
    FileExhibitContentProvider, PathPolicyTarget, TriggerEvalOutcome, evaluate_path_policy_chain,
    evaluate_path_policy_chain_with_catalog, evaluate_path_policy_chain_with_content,
    evaluate_path_policy_chain_with_exhibits, evaluate_trigger_policy_chain_deferred,
    evaluate_trigger_policy_chain_with_semantic_scores,
};
pub(super) use super::path_chain_parse::parse_and_compile_catalog_entry;
pub use super::path_chain_parse::{
    compile_path_policy_entry, compile_path_policy_entry_with_catalog,
    compile_path_policy_entry_with_catalogs, parse_and_compile_path_policy_entry,
    parse_path_policy_entry, parse_trigger_policy_entry, parse_trigger_policy_entry_syntax,
    parse_trigger_policy_entry_with_catalog, parse_trigger_policy_entry_with_catalogs,
};
use crate::discover::glob_matcher::GlobPattern;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Effective action of an ordered workspace policy chain rule (`SPEC.md` §4.2.3, §7.2).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PolicyAction {
    /// Explicitly permit the matching item.
    Allow,
    /// Explicitly exclude the matching item.
    Deny,
}

impl PolicyAction {
    /// Returns the canonical lowercase action string (`"allow"` or `"deny"`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Deny => "deny",
        }
    }
}

/// Single ordered `allow`/`deny` entry in a path policy chain (`SPEC.md` §4.2.3, §7.2).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PathPolicyEntry {
    /// Effective action (`allow` or `deny`).
    pub action: PolicyAction,
    /// Scope-relative path glob pattern or the sentinel `"all"`.
    pub pattern: String,
    /// Optional canonical `file-type:` qualifier tags (disjunctive / logical OR), permitted on
    /// `trigger-policy-chain` entries only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_types: Option<Vec<String>>,
    /// Optional line-1 `#!` shebang interpreter matcher (`match-shebang:`, disjunctive / logical
    /// OR, or `"*"`), permitted on `trigger-policy-chain` entries only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_shebang: Option<Vec<String>>,
    /// Optional lazy 8 KiB `text`/`binary` content class modifier (`content-class:`), permitted
    /// on `trigger-policy-chain` entries only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_class: Option<ContentClass>,
    /// Optional content-matching rider (`match-str:` or `match-regex:`), permitted on
    /// `trigger-policy-chain` entries only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_matcher: Option<ContentMatcher>,
    /// Optional canonical `semantic-class:` slugs (disjunctive / logical OR), permitted on
    /// `trigger-policy-chain` entries only and evaluated lazily in `classify`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantic_classes: Option<Vec<String>>,
}

impl PathPolicyEntry {
    /// Constructs an `allow` entry with the given pattern or `"all"`.
    pub fn allow(pattern: impl Into<String>) -> Self {
        Self {
            action: PolicyAction::Allow,
            pattern: pattern.into(),
            file_types: None,
            match_shebang: None,
            content_class: None,
            content_matcher: None,
            semantic_classes: None,
        }
    }

    /// Constructs a `deny` entry with the given pattern or `"all"`.
    pub fn deny(pattern: impl Into<String>) -> Self {
        Self {
            action: PolicyAction::Deny,
            pattern: pattern.into(),
            file_types: None,
            match_shebang: None,
            content_class: None,
            content_matcher: None,
            semantic_classes: None,
        }
    }

    /// Attaches a `file-type:` qualifier to this entry.
    #[must_use]
    pub fn with_file_types(mut self, file_types: Vec<String>) -> Self {
        self.file_types = Some(file_types);
        self
    }

    /// Attaches a `match-shebang:` interpreter matcher to this entry.
    #[must_use]
    pub fn with_match_shebang(mut self, interpreters: Vec<String>) -> Self {
        self.match_shebang = Some(interpreters);
        self
    }

    /// Attaches a `content-class:` (`text` | `binary`) modifier to this entry.
    #[must_use]
    pub fn with_content_class(mut self, content_class: ContentClass) -> Self {
        self.content_class = Some(content_class);
        self
    }

    /// Attaches a `match-str:` literal substring rider to this entry.
    #[must_use]
    pub fn with_match_str(mut self, patterns: Vec<String>) -> Self {
        self.content_matcher = Some(ContentMatcher::MatchStr(patterns));
        self
    }

    /// Attaches a `match-regex:` regular expression rider to this entry.
    #[must_use]
    pub fn with_match_regex(mut self, patterns: Vec<String>) -> Self {
        self.content_matcher = Some(ContentMatcher::MatchRegex(patterns));
        self
    }

    /// Attaches a `semantic-class:` lazy semantic qualifier to this entry.
    #[must_use]
    pub fn with_semantic_classes(mut self, classes: Vec<String>) -> Self {
        self.semantic_classes = Some(classes);
        self
    }

    /// Returns `true` when this entry uses the `"all"` sentinel.
    pub fn is_all(&self) -> bool {
        self.pattern == "all"
    }

    /// Returns `true` when this entry unconditionally matches every file in scope
    /// (`"all"`, `"**"`, or `"**/*"` with no `file-type:`, `match-shebang:`, `content-class:`,
    /// content-matching rider, or `semantic-class:` modifier).
    pub fn is_catch_all(&self) -> bool {
        if self.file_types.is_some()
            || self.match_shebang.is_some()
            || self.content_class.is_some()
            || self.content_matcher.is_some()
            || self.semantic_classes.is_some()
        {
            return false;
        }
        let trimmed = self.pattern.trim().trim_start_matches("./");
        matches!(trimmed, "all" | "**" | "**/*")
    }
}

impl fmt::Display for PathPolicyEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.action.as_str(), self.pattern)?;
        if let Some(types) = &self.file_types {
            write!(f, " [file-type: {}]", types.join(", "))?;
        }
        if let Some(shebangs) = &self.match_shebang {
            write!(f, " [match-shebang: {}]", shebangs.join(", "))?;
        }
        if let Some(class) = self.content_class {
            write!(f, " [content-class: {class}]")?;
        }
        if let Some(matcher) = &self.content_matcher {
            write!(f, " [{matcher}]")?;
        }
        if let Some(classes) = &self.semantic_classes {
            write!(f, " [semantic-class: {}]", classes.join(", "))?;
        }
        Ok(())
    }
}

/// Formats a slice of [`PathPolicyEntry`] items into a concise comma-separated summary for prompts.
pub fn format_path_policy_chain(entries: &[PathPolicyEntry]) -> String {
    entries
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Compiled selector for a single path policy chain rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathPolicySelector {
    /// Matches every file in scope (`all`).
    All,
    /// Matches files matching the compiled scope-relative glob pattern.
    Glob(GlobPattern),
}

impl PathPolicySelector {
    /// Returns `true` when `scope_rel_path` matches this selector.
    pub fn matches(&self, scope_rel_path: &str) -> bool {
        match self {
            Self::All => true,
            Self::Glob(glob) => glob.is_match(scope_rel_path),
        }
    }
}

/// Compiled rule in an ordered path policy chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledPathPolicyRule {
    /// Effective action when `selector` and all optional modifiers match.
    pub action: PolicyAction,
    /// Compiled path selector.
    pub selector: PathPolicySelector,
    /// Optional canonical `file-type:` tags evaluated after `selector` matches.
    pub file_types: Option<Vec<String>>,
    /// Optional `match-shebang:` interpreter names evaluated after `file_types` match.
    pub match_shebang: Option<Vec<String>>,
    /// Optional `content-class:` (`text` | `binary`) evaluated after `match_shebang` matches.
    pub content_class: Option<ContentClass>,
    /// Optional compiled content-matching rider evaluated after all raw-head modifiers match.
    pub content_matcher: Option<CompiledContentMatcher>,
    /// Optional canonical `semantic-class:` slugs evaluated lazily after all deterministic modifiers match.
    pub semantic_classes: Option<Vec<String>>,
}

/// Structured validation error for a single path policy chain entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathPolicyEntryError {
    /// Entry is not a YAML mapping.
    NotMapping,
    /// Entry contains a non-string key.
    NonStringKey,
    /// Entry contains an unrecognized key.
    UnknownKey(String),
    /// Entry specifies both `allow` and `deny`.
    BothAllowAndDeny,
    /// Entry specifies neither `allow` nor `deny`.
    MissingAction,
    /// Action selector value is not a string.
    NonStringPattern,
    /// Action selector value is empty or whitespace-only.
    EmptyPattern,
    /// Pattern begins with a leading `/` (must be scope-relative).
    LeadingSlash(String),
    /// Pattern contains a `..` directory traversal segment.
    DirectoryTraversal(String),
    /// Action selector pattern embeds a modifier key prefix (e.g., `allow: "file-type:rust"`).
    MisplacedModifierPrefix {
        /// Action polarity (`allow` or `deny`) declared on the entry.
        action: PolicyAction,
        /// Raw selector pattern string authored in YAML.
        pattern: String,
        /// Canonical sibling modifier key name (e.g., `"file-type"`, `"match-regex"`).
        modifier: &'static str,
        /// Trimmed value extracted after the colon prefix.
        value: String,
    },
    /// Pattern failed glob compilation.
    InvalidGlob {
        /// Raw pattern string.
        pattern: String,
        /// Underlying glob syntax error message.
        message: String,
    },
    /// `file-type` qualifier is not a string or list of strings.
    InvalidFileTypeType,
    /// `file-type` qualifier is empty, null, or contains an empty slug.
    EmptyFileType,
    /// `file-type` qualifier contains a slug not in the visible `file-type:` catalog.
    UnknownFileType {
        /// The unrecognized slug authored in frontmatter.
        slug: String,
        /// Optional canonical suggestion (from alias hints or edit distance).
        suggestion: Option<String>,
    },
    /// `match-shebang` modifier is not a string or list of strings.
    InvalidMatchShebangType,
    /// `match-shebang` modifier is empty, null, or contains an empty/whitespace-only interpreter.
    EmptyMatchShebang,
    /// `match-shebang` contains a path separator or internal whitespace instead of an interpreter basename.
    InvalidMatchShebangValue {
        /// The offending interpreter value.
        value: String,
    },
    /// `content-class` modifier is not a string.
    InvalidContentClassType,
    /// `content-class` modifier is not `"text"` or `"binary"`.
    InvalidContentClass {
        /// The unrecognized value authored in frontmatter.
        value: String,
    },
    /// Entry specifies both `match-str` and `match-regex` (mutually exclusive).
    BothMatchStrAndMatchRegex,
    /// Content rider (`match-str` or `match-regex`) is not a string or list of strings.
    InvalidContentMatcherType {
        /// Rider key name (`"match-str"` or `"match-regex"`).
        key: &'static str,
    },
    /// Content rider (`match-str` or `match-regex`) is an empty string, empty list, or contains an empty string.
    EmptyContentMatcher {
        /// Rider key name (`"match-str"` or `"match-regex"`).
        key: &'static str,
    },
    /// `match-regex` pattern failed regular expression compilation.
    InvalidRegex {
        /// Raw regex pattern string.
        pattern: String,
        /// Underlying regex syntax error message.
        message: String,
    },
    /// `semantic-class` modifier is not a string or list of strings.
    InvalidSemanticClassValue,
    /// `semantic-class` modifier is empty, null, or contains an empty/whitespace-only slug.
    EmptySemanticClass,
    /// `semantic-class` modifier contains a slug not in `canons/semantic-classes.yaml`.
    UnknownSemanticClass {
        /// The unrecognized slug authored in frontmatter.
        slug: String,
        /// Optional canonical suggestion (from alias hints or edit distance).
        suggestion: Option<String>,
    },
    /// `content-class: binary` combined with `semantic-class:` is statically unsatisfiable.
    UnsatisfiableBinarySemanticClass,
    /// `semantic-class:` is prohibited inside `file-types.yaml` catalogs.
    SemanticClassForbiddenInFileTypes,
}

impl PathPolicyEntryError {
    /// Formats a remediation message for [`Self::MisplacedModifierPrefix`] inside a
    /// `trigger-policy-chain` action selector (`SPEC.md` §4.2.3), returning `None` for other
    /// error variants.
    pub(crate) fn format_misplaced_modifier_trigger_hint(&self) -> Option<String> {
        let Self::MisplacedModifierPrefix {
            action,
            pattern,
            modifier,
            value,
        } = self
        else {
            return None;
        };
        let example_val = if value.is_empty() {
            "<value>"
        } else {
            value.as_str()
        };
        let action_str = action.as_str();
        Some(format!(
            "Pattern '{pattern}' in 'trigger-policy-chain' embeds a modifier prefix inside '{action_str}:'. Use '{action_str}: all' with sibling '{modifier}: {example_val}' instead (SPEC.md §4.2.3)."
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_yaml::Value;
    use std::borrow::Cow;

    #[test]
    fn path_only_parser_rejects_content_riders_while_trigger_parser_accepts_them() {
        let yaml: Value = serde_yaml::from_str(
            r#"
deny: "**/*.ts"
match-str: ["@generated", "DO NOT EDIT"]
"#,
        )
        .expect("yaml");

        assert!(matches!(
            parse_path_policy_entry(&yaml),
            Err(PathPolicyEntryError::UnknownKey(k)) if k == "match-str"
        ));

        let parsed = parse_trigger_policy_entry(&yaml).expect("trigger entry");
        assert_eq!(parsed.action, PolicyAction::Deny);
        assert_eq!(parsed.pattern, "**/*.ts");
        assert_eq!(
            parsed.content_matcher,
            Some(ContentMatcher::MatchStr(vec![
                "@generated".to_string(),
                "DO NOT EDIT".to_string(),
            ]))
        );
        assert_eq!(
            format_path_policy_chain(&[parsed]),
            "deny **/*.ts [match-str: \"@generated\", \"DO NOT EDIT\"]"
        );
    }

    #[test]
    fn trigger_parser_validates_exclusivity_emptiness_types_and_regex_syntax() {
        let both: Value =
            serde_yaml::from_str("allow: all\nmatch-str: foo\nmatch-regex: bar").expect("yaml");
        assert_eq!(
            parse_trigger_policy_entry(&both),
            Err(PathPolicyEntryError::BothMatchStrAndMatchRegex)
        );

        let empty_str: Value = serde_yaml::from_str("allow: all\nmatch-str: \"\"").expect("yaml");
        assert_eq!(
            parse_trigger_policy_entry(&empty_str),
            Err(PathPolicyEntryError::EmptyContentMatcher { key: "match-str" })
        );

        let empty_list: Value = serde_yaml::from_str("allow: all\nmatch-regex: []").expect("yaml");
        assert_eq!(
            parse_trigger_policy_entry(&empty_list),
            Err(PathPolicyEntryError::EmptyContentMatcher { key: "match-regex" })
        );

        let bad_type: Value = serde_yaml::from_str("allow: all\nmatch-str: 42").expect("yaml");
        assert_eq!(
            parse_trigger_policy_entry(&bad_type),
            Err(PathPolicyEntryError::InvalidContentMatcherType { key: "match-str" })
        );

        let bad_regex: Value =
            serde_yaml::from_str("allow: all\nmatch-regex: \"[unclosed\"").expect("yaml");
        assert!(matches!(
            parse_trigger_policy_entry(&bad_regex),
            Err(PathPolicyEntryError::InvalidRegex { pattern, .. }) if pattern == "[unclosed"
        ));

        // Leading/trailing spaces in match-str are preserved verbatim.
        let spaced: Value =
            serde_yaml::from_str("allow: all\nmatch-str: \"  return \"").expect("yaml");
        let parsed = parse_trigger_policy_entry(&spaced).expect("spaced");
        assert_eq!(
            parsed.content_matcher,
            Some(ContentMatcher::MatchStr(vec!["  return ".to_string()]))
        );
    }

    #[test]
    fn evaluation_short_circuits_and_respects_regex_defaults_and_inline_flags() {
        let rules = vec![
            compile_path_policy_entry(
                &PathPolicyEntry::deny("**/*.ts")
                    .with_match_str(vec!["@generated".to_string(), "DO NOT EDIT".to_string()]),
            )
            .expect("rule 1"),
            compile_path_policy_entry(&PathPolicyEntry::allow("**/*.ts")).expect("rule 2"),
            compile_path_policy_entry(
                &PathPolicyEntry::allow("all")
                    .with_match_regex(vec![r"^#!/.*\b(?:ba)?sh\b".to_string()]),
            )
            .expect("rule 3"),
            compile_path_policy_entry(
                &PathPolicyEntry::allow("**/*.txt")
                    .with_match_regex(vec![r"(?im)^//.*generated".to_string()]),
            )
            .expect("rule 4"),
        ];

        // Path glob does not match rule 1 (or rule 2), matches rule 3 (`all`): load_content called once.
        let mut calls = 0usize;
        let shebang_script = evaluate_path_policy_chain_with_content(&rules, "bin/deploy", || {
            calls += 1;
            Some(Cow::Borrowed("#!/usr/bin/env bash\necho hi\n"))
        });
        assert_eq!(shebang_script, Some(PolicyAction::Allow));
        assert_eq!(calls, 1);

        // `^` anchors to start of file by default, so shebang on line 2 does NOT match rule 3.
        let non_line1_shebang =
            evaluate_path_policy_chain_with_content(&rules, "docs/example", || {
                Some(Cow::Borrowed("example:\n#!/bin/bash\n"))
            });
        assert_eq!(non_line1_shebang, None);

        // Inline `(?im)` matches case-insensitively on a later line.
        let multiline_ci = evaluate_path_policy_chain_with_content(&rules, "notes/out.txt", || {
            Some(Cow::Borrowed("/* license */\n// AUTO-GENERATED FILE\n"))
        });
        assert_eq!(multiline_ci, Some(PolicyAction::Allow));

        // `match-str` is case-sensitive: lowercase "do not edit" does not trigger the deny rule.
        let case_sensitive = evaluate_path_policy_chain_with_content(&rules, "src/app.ts", || {
            Some(Cow::Borrowed("// do not edit\nexport const x = 1;\n"))
        });
        assert_eq!(case_sensitive, Some(PolicyAction::Allow));

        // Matching second OR needle denies the .ts file.
        let denied_generated =
            evaluate_path_policy_chain_with_content(&rules, "src/gen.ts", || {
                Some(Cow::Borrowed("// DO NOT EDIT\nexport const x = 1;\n"))
            });
        assert_eq!(denied_generated, Some(PolicyAction::Deny));

        // Missing/unreadable content (`None`) evaluates qualified rule as non-match, falling through to rule 2.
        let missing_content =
            evaluate_path_policy_chain_with_content(&rules, "src/app.ts", || None);
        assert_eq!(missing_content, Some(PolicyAction::Allow));
    }
}
