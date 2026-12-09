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
}

impl PathPolicyEntry {
    /// Constructs an `allow` entry with the given pattern or `"all"`.
    pub fn allow(pattern: impl Into<String>) -> Self {
        Self {
            action: PolicyAction::Allow,
            pattern: pattern.into(),
        }
    }

    /// Constructs a `deny` entry with the given pattern or `"all"`.
    pub fn deny(pattern: impl Into<String>) -> Self {
        Self {
            action: PolicyAction::Deny,
            pattern: pattern.into(),
        }
    }

    /// Returns `true` when this entry uses the `"all"` sentinel.
    pub fn is_all(&self) -> bool {
        self.pattern == "all"
    }

    /// Returns `true` when this entry unconditionally matches every file in scope
    /// (`"all"`, `"**"`, or `"**/*"`).
    pub fn is_catch_all(&self) -> bool {
        let trimmed = self.pattern.trim().trim_start_matches("./");
        matches!(trimmed, "all" | "**" | "**/*")
    }
}

impl fmt::Display for PathPolicyEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.action.as_str(), self.pattern)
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
    /// Effective action when `selector` matches.
    pub action: PolicyAction,
    /// Compiled path selector.
    pub selector: PathPolicySelector,
}

/// Structured validation error for a single path policy chain entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathPolicyEntryError {
    /// Entry is not a YAML mapping.
    NotMapping,
    /// Entry contains a non-string key.
    NonStringKey,
    /// Entry contains an unrecognized key (only `allow` and `deny` are permitted).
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
}

/// Validates and parses a raw YAML mapping value into a [`PathPolicyEntry`].
///
/// Enforces single-key polarity (`allow` or `deny`), non-empty string selector,
/// scope-relative path containment (no leading `/` or `../`), and valid glob syntax.
///
/// # Errors
///
/// Returns [`PathPolicyEntryError`] when `item` is not a YAML mapping (`NotMapping`),
/// has non-string or unrecognized keys (`NonStringKey`, `UnknownKey`), omits or combines
/// `allow`/`deny` (`MissingAction`, `BothAllowAndDeny`), provides a non-string or empty
/// selector (`NonStringPattern`, `EmptyPattern`), uses a leading `/` or `..` traversal
/// (`LeadingSlash`, `DirectoryTraversal`), or contains an invalid glob (`InvalidGlob`).
pub fn parse_path_policy_entry(item: &Value) -> Result<PathPolicyEntry, PathPolicyEntryError> {
    let Some(mapping) = item.as_mapping() else {
        return Err(PathPolicyEntryError::NotMapping);
    };

    for key in mapping.keys() {
        let Some(key_str) = key.as_str() else {
            return Err(PathPolicyEntryError::NonStringKey);
        };
        if !matches!(key_str, "allow" | "deny") {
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

    let entry = PathPolicyEntry {
        action,
        pattern: trimmed.to_string(),
    };
    // Validate scope containment and glob syntax eagerly.
    let _ = compile_path_policy_entry(&entry)?;
    Ok(entry)
}

/// Compiles a [`PathPolicyEntry`] into a [`CompiledPathPolicyRule`].
///
/// # Errors
///
/// Returns [`PathPolicyEntryError`] if `entry.pattern` is empty (`EmptyPattern`), starts
/// with a leading `/` (`LeadingSlash`), contains a `..` traversal segment
/// (`DirectoryTraversal`), or fails glob compilation (`InvalidGlob`).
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

    Ok(CompiledPathPolicyRule {
        action: entry.action,
        selector,
    })
}

/// Parses and compiles a raw YAML path policy chain entry in one step.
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

/// Evaluates an ordered path policy chain top-to-bottom (first match wins) against `scope_rel_path`.
///
/// Returns `Some(PolicyAction)` on the first matching rule, or `None` when no rule matches.
pub fn evaluate_path_policy_chain(
    rules: &[CompiledPathPolicyRule],
    scope_rel_path: &str,
) -> Option<PolicyAction> {
    for rule in rules {
        if rule.selector.matches(scope_rel_path) {
            return Some(rule.action);
        }
    }
    None
}
