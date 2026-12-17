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

use super::content_matcher::{
    CompiledContentMatcher, ContentMatcher, compile_content_matcher, parse_optional_content_matcher,
};
use super::file_type::parse_optional_file_types;
use super::file_type_catalog::FileTypeCatalog;
use super::leaf_modifiers::{
    ContentClass, parse_optional_content_class, parse_optional_match_shebang,
    validate_match_shebang_list,
};
pub use super::path_chain_eval::{
    FileExhibitContentProvider, evaluate_path_policy_chain,
    evaluate_path_policy_chain_with_catalog, evaluate_path_policy_chain_with_content,
    evaluate_path_policy_chain_with_exhibits,
};
use crate::discover::glob_matcher::GlobPattern;
use serde::{Deserialize, Serialize};
use serde_yaml::Value;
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

    /// Returns `true` when this entry uses the `"all"` sentinel.
    pub fn is_all(&self) -> bool {
        self.pattern == "all"
    }

    /// Returns `true` when this entry unconditionally matches every file in scope
    /// (`"all"`, `"**"`, or `"**/*"` with no `file-type:`, `match-shebang:`, `content-class:`,
    /// or content-matching rider).
    pub fn is_catch_all(&self) -> bool {
        if self.file_types.is_some()
            || self.match_shebang.is_some()
            || self.content_class.is_some()
            || self.content_matcher.is_some()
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
}

/// Validates and parses a raw YAML mapping value into a path-only [`PathPolicyEntry`]
/// (rejecting auxiliary keys such as `match-str` / `match-regex`, per `SPEC.md` §7.2).
///
/// # Errors
///
/// Returns [`PathPolicyEntryError`] on any YAML structure, polarity, scope-containment,
/// or glob syntax violation.
pub fn parse_path_policy_entry(item: &Value) -> Result<PathPolicyEntry, PathPolicyEntryError> {
    parse_entry_impl(item, false, Some(FileTypeCatalog::builtin()))
}

/// Validates and parses a raw YAML mapping value into a `trigger-policy-chain` [`PathPolicyEntry`],
/// checking `file-type:` slugs against the built-in catalog (`SPEC.md` §4.2.3).
///
/// # Errors
///
/// Returns [`PathPolicyEntryError`] on any YAML structure, polarity, scope-containment,
/// glob syntax, `file-type:` membership, content-rider exclusivity/type/emptiness, or regex syntax violation.
pub fn parse_trigger_policy_entry(item: &Value) -> Result<PathPolicyEntry, PathPolicyEntryError> {
    parse_trigger_policy_entry_with_catalog(item, FileTypeCatalog::builtin())
}

/// Validates and parses a raw YAML mapping value into a `trigger-policy-chain` [`PathPolicyEntry`]
/// without checking `file-type:` membership against any catalog (used by pure single-file canon
/// parsing so scoped `<scope>/.canons/file-types.yaml` slugs are preserved for `discover` and `validate`).
///
/// # Errors
///
/// Returns [`PathPolicyEntryError`] on any YAML structure, polarity, scope-containment,
/// glob syntax, modifier syntax, content-rider exclusivity/type/emptiness, or regex syntax violation.
pub fn parse_trigger_policy_entry_syntax(
    item: &Value,
) -> Result<PathPolicyEntry, PathPolicyEntryError> {
    parse_entry_impl(item, true, None)
}

/// Validates and parses a raw YAML mapping value into a `trigger-policy-chain` [`PathPolicyEntry`],
/// validating `file-type:` slugs against `catalog` (`SPEC.md` §4.2.3, §7.5).
///
/// # Errors
///
/// Returns [`PathPolicyEntryError`] on any YAML structure, polarity, scope-containment,
/// glob syntax, `file-type:` membership, content-rider exclusivity/type/emptiness, or regex syntax violation.
pub fn parse_trigger_policy_entry_with_catalog(
    item: &Value,
    catalog: &FileTypeCatalog,
) -> Result<PathPolicyEntry, PathPolicyEntryError> {
    parse_entry_impl(item, true, Some(catalog))
}

/// Parses and compiles a `file-types.yaml` catalog rule entry without checking `file-type:` slugs
/// against the global built-in registry (the catalog loader validates cross-references and DAG
/// acyclicity across the whole catalog).
pub(super) fn parse_and_compile_catalog_entry(
    item: &Value,
) -> Result<CompiledPathPolicyRule, PathPolicyEntryError> {
    let entry = parse_entry_impl(item, true, None)?;
    compile_entry_impl(&entry, None)
}

fn parse_entry_impl(
    item: &Value,
    allow_riders: bool,
    catalog: Option<&FileTypeCatalog>,
) -> Result<PathPolicyEntry, PathPolicyEntryError> {
    let Some(mapping) = item.as_mapping() else {
        return Err(PathPolicyEntryError::NotMapping);
    };

    for key in mapping.keys() {
        let Some(key_str) = key.as_str() else {
            return Err(PathPolicyEntryError::NonStringKey);
        };
        let is_allowed = matches!(key_str, "allow" | "deny")
            || (allow_riders
                && matches!(
                    key_str,
                    "file-type" | "match-shebang" | "content-class" | "match-str" | "match-regex"
                ));
        if !is_allowed {
            return Err(PathPolicyEntryError::UnknownKey(key_str.to_string()));
        }
    }

    let allow_val = mapping.get(Value::String("allow".to_string()));
    let deny_val = mapping.get(Value::String("deny".to_string()));

    let (action, selector_val) = match (allow_val, deny_val) {
        (Some(v), None) => (PolicyAction::Allow, v),
        (None, Some(v)) => (PolicyAction::Deny, v),
        (Some(_), Some(_)) => return Err(PathPolicyEntryError::BothAllowAndDeny),
        (None, None) => return Err(PathPolicyEntryError::MissingAction),
    };

    let Some(selector_str) = selector_val.as_str() else {
        return Err(PathPolicyEntryError::NonStringPattern);
    };
    let trimmed = selector_str.trim();
    if trimmed.is_empty() {
        return Err(PathPolicyEntryError::EmptyPattern);
    }

    let file_types = if allow_riders {
        parse_optional_file_types(mapping, false)?
    } else {
        None
    };

    let match_shebang = if allow_riders {
        parse_optional_match_shebang(mapping)?
    } else {
        None
    };

    let content_class = if allow_riders {
        parse_optional_content_class(mapping)?
    } else {
        None
    };

    let content_matcher = if allow_riders {
        parse_optional_content_matcher(mapping)?
    } else {
        None
    };

    let entry = PathPolicyEntry {
        action,
        pattern: trimmed.to_string(),
        file_types,
        match_shebang,
        content_class,
        content_matcher,
    };
    // Validate scope containment, glob syntax, regex syntax, and (when enabled) file-type slugs eagerly.
    let _ = compile_entry_impl(&entry, catalog)?;
    Ok(entry)
}

/// Compiles a [`PathPolicyEntry`] into a [`CompiledPathPolicyRule`].
///
/// # Errors
///
/// Returns [`PathPolicyEntryError`] if `entry.pattern` is empty (`EmptyPattern`), starts
/// with a leading `/` (`LeadingSlash`), contains a `..` traversal segment
/// (`DirectoryTraversal`), fails glob compilation (`InvalidGlob`), or contains an empty
/// or syntactically invalid content matcher (`EmptyContentMatcher`, `InvalidRegex`).
pub fn compile_path_policy_entry(
    entry: &PathPolicyEntry,
) -> Result<CompiledPathPolicyRule, PathPolicyEntryError> {
    compile_entry_impl(entry, Some(FileTypeCatalog::builtin()))
}

/// Validates and compiles a [`PathPolicyEntry`] against `catalog`, allowing scoped custom
/// `file-type:` qualifiers (`SPEC.md` §7.5).
///
/// # Errors
///
/// Returns [`PathPolicyEntryError`] on any pattern, `file-type:`, modifier, or regex error.
pub fn compile_path_policy_entry_with_catalog(
    entry: &PathPolicyEntry,
    catalog: &FileTypeCatalog,
) -> Result<CompiledPathPolicyRule, PathPolicyEntryError> {
    compile_entry_impl(entry, Some(catalog))
}

fn compile_entry_impl(
    entry: &PathPolicyEntry,
    catalog: Option<&FileTypeCatalog>,
) -> Result<CompiledPathPolicyRule, PathPolicyEntryError> {
    let trimmed = entry.pattern.trim();
    if trimmed.is_empty() {
        return Err(PathPolicyEntryError::EmptyPattern);
    }

    let selector = if trimmed == "all" {
        PathPolicySelector::All
    } else {
        let posix = trimmed.replace('\\', "/");
        if posix.starts_with('/') {
            return Err(PathPolicyEntryError::LeadingSlash(trimmed.to_string()));
        }
        if posix.split('/').any(|seg| seg == "..") {
            return Err(PathPolicyEntryError::DirectoryTraversal(
                trimmed.to_string(),
            ));
        }
        let glob =
            GlobPattern::parse(trimmed).map_err(|err| PathPolicyEntryError::InvalidGlob {
                pattern: trimmed.to_string(),
                message: err.message,
            })?;
        PathPolicySelector::Glob(glob)
    };

    if let Some(cat) = catalog
        && let Some(tags) = &entry.file_types
    {
        cat.validate_file_type_list(tags)?;
    }

    if let Some(interpreters) = &entry.match_shebang {
        validate_match_shebang_list(interpreters)?;
    }

    let content_matcher = entry
        .content_matcher
        .as_ref()
        .map(compile_content_matcher)
        .transpose()?;

    Ok(CompiledPathPolicyRule {
        action: entry.action,
        selector,
        file_types: entry.file_types.clone(),
        match_shebang: entry.match_shebang.clone(),
        content_class: entry.content_class,
        content_matcher,
    })
}

/// Parses and compiles a raw YAML path-only policy chain entry in one step.
///
/// # Errors
///
/// Returns [`PathPolicyEntryError`] for any YAML structure, polarity, scope-containment,
/// or glob syntax violation documented by [`parse_path_policy_entry`] and
/// [`compile_path_policy_entry`].
pub fn parse_and_compile_path_policy_entry(
    item: &Value,
) -> Result<CompiledPathPolicyRule, PathPolicyEntryError> {
    let entry = parse_path_policy_entry(item)?;
    compile_path_policy_entry(&entry)
}

#[cfg(test)]
mod tests {
    use super::*;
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
