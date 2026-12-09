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
use super::file_type::{matches_file_types, parse_optional_file_types, validate_file_type_list};
use crate::discover::glob_matcher::GlobPattern;
use serde::{Deserialize, Serialize};
use serde_yaml::Value;
use std::borrow::Cow;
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
            content_matcher: None,
        }
    }

    /// Constructs a `deny` entry with the given pattern or `"all"`.
    pub fn deny(pattern: impl Into<String>) -> Self {
        Self {
            action: PolicyAction::Deny,
            pattern: pattern.into(),
            file_types: None,
            content_matcher: None,
        }
    }

    /// Attaches a `file-type:` qualifier to this entry.
    #[must_use]
    pub fn with_file_types(mut self, file_types: Vec<String>) -> Self {
        self.file_types = Some(file_types);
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
    /// (`"all"`, `"**"`, or `"**/*"` with no `file-type:` or content-matching rider).
    pub fn is_catch_all(&self) -> bool {
        if self.file_types.is_some() || self.content_matcher.is_some() {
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
    /// Effective action when `selector` (and optional `file_types` / `content_matcher`) matches.
    pub action: PolicyAction,
    /// Compiled path selector.
    pub selector: PathPolicySelector,
    /// Optional canonical `file-type:` tags evaluated after `selector` matches.
    pub file_types: Option<Vec<String>>,
    /// Optional compiled content-matching rider evaluated after `selector` and `file_types` match.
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
    /// `file-type` qualifier contains a slug not in the canonical v1 registry.
    UnknownFileType {
        /// The unrecognized slug authored in frontmatter.
        slug: String,
        /// Optional canonical suggestion (from alias hints or edit distance).
        suggestion: Option<&'static str>,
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
    parse_entry_impl(item, false)
}

/// Validates and parses a raw YAML mapping value into a `trigger-policy-chain` [`PathPolicyEntry`],
/// permitting optional mutually exclusive `match-str:` / `match-regex:` content riders (`SPEC.md` §4.2.3).
///
/// # Errors
///
/// Returns [`PathPolicyEntryError`] on any YAML structure, polarity, scope-containment,
/// glob syntax, content-rider exclusivity/type/emptiness, or regex syntax violation.
pub fn parse_trigger_policy_entry(item: &Value) -> Result<PathPolicyEntry, PathPolicyEntryError> {
    parse_entry_impl(item, true)
}

fn parse_entry_impl(
    item: &Value,
    allow_riders: bool,
) -> Result<PathPolicyEntry, PathPolicyEntryError> {
    let Some(mapping) = item.as_mapping() else {
        return Err(PathPolicyEntryError::NotMapping);
    };

    for key in mapping.keys() {
        let Some(key_str) = key.as_str() else {
            return Err(PathPolicyEntryError::NonStringKey);
        };
        let is_allowed = matches!(key_str, "allow" | "deny")
            || (allow_riders && matches!(key_str, "file-type" | "match-str" | "match-regex"));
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
        parse_optional_file_types(mapping)?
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
        content_matcher,
    };
    // Validate scope containment, glob syntax, file-type slugs, and regex syntax eagerly.
    let _ = compile_path_policy_entry(&entry)?;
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

    if let Some(tags) = &entry.file_types {
        validate_file_type_list(tags)?;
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

/// Evaluates an ordered path-only policy chain top-to-bottom (first match wins) against `scope_rel_path`.
///
/// Returns `Some(PolicyAction)` on the first matching rule, or `None` when no rule matches.
pub fn evaluate_path_policy_chain(
    rules: &[CompiledPathPolicyRule],
    scope_rel_path: &str,
) -> Option<PolicyAction> {
    evaluate_path_policy_chain_with_content(rules, scope_rel_path, || None)
}

/// Lazy content provider for evaluating `file-type:` peeks and content-matching riders
/// (`match-str:` / `match-regex:`) against a single target file.
pub trait FileExhibitContentProvider {
    /// Lazily loads up to 8 KiB of raw post-patch bytes for extensionless shebang peeks
    /// or `text`/`binary` sniffing.
    fn load_raw_head(&mut self) -> Option<Vec<u8>>;
    /// Lazily loads full scannable post-patch UTF-8 content for `match-str:` / `match-regex:`.
    fn load_content(&mut self) -> Option<&str>;
}

/// Evaluates an ordered path (and optional `file-type:` / content) policy chain top-to-bottom (first match wins).
///
/// Short-circuits on path selectors: `load_content` is invoked lazily at most once per file,
/// and only when a rule with a `file-type:` peek or content matcher matches `scope_rel_path`.
/// When `load_content` returns `None` (e.g. deleted, binary, missing, or oversized file),
/// content-qualified rules evaluate as non-matching.
pub fn evaluate_path_policy_chain_with_content<'a, F>(
    rules: &[CompiledPathPolicyRule],
    scope_rel_path: &str,
    mut load_content: F,
) -> Option<PolicyAction>
where
    F: FnMut() -> Option<Cow<'a, str>>,
{
    let mut cached_content: Option<Option<Cow<'a, str>>> = None;

    for rule in rules {
        if !rule.selector.matches(scope_rel_path) {
            continue;
        }
        if let Some(tags) = &rule.file_types {
            let matched = matches_file_types(scope_rel_path, tags, &mut || {
                cached_content
                    .get_or_insert_with(&mut load_content)
                    .as_deref()
                    .map(|s| s.as_bytes().to_vec())
            });
            if !matched {
                continue;
            }
        }
        let Some(matcher) = &rule.content_matcher else {
            return Some(rule.action);
        };
        let content_opt = cached_content.get_or_insert_with(&mut load_content);
        if let Some(content) = content_opt.as_deref()
            && matcher.matches(content)
        {
            return Some(rule.action);
        }
    }
    None
}

/// Evaluates an ordered path, `file-type:`, and content policy chain top-to-bottom (first match wins)
/// using a [`FileExhibitContentProvider`] for separate lazy raw-head byte loading and full UTF-8 content loading.
pub fn evaluate_path_policy_chain_with_exhibits<P: FileExhibitContentProvider>(
    rules: &[CompiledPathPolicyRule],
    scope_rel_path: &str,
    provider: &mut P,
) -> Option<PolicyAction> {
    for rule in rules {
        if !rule.selector.matches(scope_rel_path) {
            continue;
        }
        if let Some(tags) = &rule.file_types
            && !matches_file_types(scope_rel_path, tags, &mut || provider.load_raw_head())
        {
            continue;
        }
        let Some(matcher) = &rule.content_matcher else {
            return Some(rule.action);
        };
        if let Some(content) = provider.load_content()
            && matcher.matches(content)
        {
            return Some(rule.action);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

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
