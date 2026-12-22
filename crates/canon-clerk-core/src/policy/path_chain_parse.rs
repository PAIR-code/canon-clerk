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

//! YAML parsing and glob/regex/modifier compilation for [`PathPolicyEntry`] rules (`SPEC.md` §4.2.3, §7.2).

use super::content_matcher::{compile_content_matcher, parse_optional_content_matcher};
use super::file_type::parse_optional_file_types;
use super::file_type_catalog::FileTypeCatalog;
use super::leaf_modifiers::{
    ContentClass, parse_optional_content_class, parse_optional_match_shebang,
    validate_match_shebang_list,
};
use super::path_chain::{
    CompiledPathPolicyRule, PathPolicyEntry, PathPolicyEntryError, PathPolicySelector, PolicyAction,
};
use super::semantic_class_catalog::{SemanticClassCatalog, parse_optional_semantic_classes};
use crate::discover::glob_matcher::GlobPattern;
use serde_yaml::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EntryParseMode {
    PathOnly,
    FileTypeCatalog,
    TriggerChain,
}

impl EntryParseMode {
    const fn allows_riders(self) -> bool {
        !matches!(self, Self::PathOnly)
    }

    const fn allows_semantic_class(self) -> bool {
        matches!(self, Self::TriggerChain)
    }
}

/// Validates and parses a raw YAML mapping value into a path-only [`PathPolicyEntry`]
/// (rejecting auxiliary keys such as `match-str` / `match-regex`, per `SPEC.md` §7.2).
///
/// # Errors
///
/// Returns [`PathPolicyEntryError`] on any YAML structure, polarity, scope-containment,
/// or glob syntax violation.
pub fn parse_path_policy_entry(item: &Value) -> Result<PathPolicyEntry, PathPolicyEntryError> {
    parse_entry_impl(
        item,
        EntryParseMode::PathOnly,
        Some(FileTypeCatalog::embedded()),
        Some(SemanticClassCatalog::embedded()),
    )
}

/// Validates and parses a raw YAML mapping value into a `trigger-policy-chain` [`PathPolicyEntry`],
/// checking `file-type:` and `semantic-class:` slugs against the built-in catalogs (`SPEC.md` §4.2.3).
///
/// # Errors
///
/// Returns [`PathPolicyEntryError`] on any YAML structure, polarity, scope-containment,
/// glob syntax, `file-type:`/`semantic-class:` membership, content-rider exclusivity/type/emptiness,
/// or regex syntax violation.
pub fn parse_trigger_policy_entry(item: &Value) -> Result<PathPolicyEntry, PathPolicyEntryError> {
    parse_trigger_policy_entry_with_catalogs(
        item,
        FileTypeCatalog::embedded(),
        SemanticClassCatalog::embedded(),
    )
}

/// Validates and parses a raw YAML mapping value into a `trigger-policy-chain` [`PathPolicyEntry`]
/// without validating `file-type:` or `semantic-class:` slugs against any catalog, deferring
/// membership checks to scope-aware resolution (`SPEC.md` §4.2.3, §7.5, §7.6).
///
/// # Errors
///
/// Returns [`PathPolicyEntryError`] on any YAML structure, polarity, scope-containment,
/// glob syntax, modifier syntax, content-rider exclusivity/type/emptiness, or regex syntax violation.
pub fn parse_trigger_policy_entry_syntax(
    item: &Value,
) -> Result<PathPolicyEntry, PathPolicyEntryError> {
    parse_entry_impl(item, EntryParseMode::TriggerChain, None, None)
}

/// Validates and parses a raw YAML mapping value into a `trigger-policy-chain` [`PathPolicyEntry`],
/// validating `file-type:` slugs against `catalog` and `semantic-class:` slugs against the built-in
/// catalog (`SPEC.md` §4.2.3, §7.5).
///
/// # Errors
///
/// Returns [`PathPolicyEntryError`] on any YAML structure, polarity, scope-containment,
/// glob syntax, `file-type:`/`semantic-class:` membership, content-rider exclusivity/type/emptiness,
/// or regex syntax violation.
pub fn parse_trigger_policy_entry_with_catalog(
    item: &Value,
    catalog: &FileTypeCatalog,
) -> Result<PathPolicyEntry, PathPolicyEntryError> {
    parse_trigger_policy_entry_with_catalogs(item, catalog, SemanticClassCatalog::embedded())
}

/// Validates and parses a raw YAML mapping value into a `trigger-policy-chain` [`PathPolicyEntry`],
/// validating `file-type:` slugs against `file_type_catalog` and `semantic-class:` slugs against
/// `semantic_class_catalog` (`SPEC.md` §4.2.3, §7.5, §7.6).
///
/// # Errors
///
/// Returns [`PathPolicyEntryError`] on any YAML structure, polarity, scope-containment,
/// glob syntax, `file-type:`/`semantic-class:` membership, content-rider exclusivity/type/emptiness,
/// or regex syntax violation.
pub fn parse_trigger_policy_entry_with_catalogs(
    item: &Value,
    file_type_catalog: &FileTypeCatalog,
    semantic_class_catalog: &SemanticClassCatalog,
) -> Result<PathPolicyEntry, PathPolicyEntryError> {
    parse_entry_impl(
        item,
        EntryParseMode::TriggerChain,
        Some(file_type_catalog),
        Some(semantic_class_catalog),
    )
}

/// Parses and compiles a `file-types.yaml` catalog rule entry without checking `file-type:` slugs
/// against the global built-in registry (the catalog loader validates cross-references and DAG
/// acyclicity across the whole catalog).
pub(super) fn parse_and_compile_catalog_entry(
    item: &Value,
) -> Result<CompiledPathPolicyRule, PathPolicyEntryError> {
    let entry = parse_entry_impl(item, EntryParseMode::FileTypeCatalog, None, None)?;
    compile_entry_impl(&entry, None, None)
}

fn parse_entry_impl(
    item: &Value,
    mode: EntryParseMode,
    file_type_catalog: Option<&FileTypeCatalog>,
    semantic_class_catalog: Option<&SemanticClassCatalog>,
) -> Result<PathPolicyEntry, PathPolicyEntryError> {
    let allow_riders = mode.allows_riders();
    let allow_semantic_class = mode.allows_semantic_class();
    let Some(mapping) = item.as_mapping() else {
        return Err(PathPolicyEntryError::NotMapping);
    };

    for key in mapping.keys() {
        let Some(key_str) = key.as_str() else {
            return Err(PathPolicyEntryError::NonStringKey);
        };
        if key_str == "semantic-class" && allow_riders && !allow_semantic_class {
            return Err(PathPolicyEntryError::SemanticClassForbiddenInFileTypes);
        }
        let is_allowed = matches!(key_str, "allow" | "deny")
            || (allow_riders
                && matches!(
                    key_str,
                    "file-type" | "match-shebang" | "content-class" | "match-str" | "match-regex"
                ))
            || (allow_semantic_class && key_str == "semantic-class");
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

    let semantic_classes = if allow_semantic_class {
        parse_optional_semantic_classes(mapping)?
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
        semantic_classes,
    };
    let _ = compile_entry_impl(&entry, file_type_catalog, semantic_class_catalog)?;
    Ok(entry)
}

/// Compiles a [`PathPolicyEntry`] into a [`CompiledPathPolicyRule`], validating any declared
/// `file-type:` and `semantic-class:` qualifiers against the built-in catalogs.
///
/// # Errors
///
/// Returns [`PathPolicyEntryError`] if `entry.pattern` is empty (`EmptyPattern`), embeds a
/// misplaced modifier prefix (`MisplacedModifierPrefix`), starts with a leading `/`
/// (`LeadingSlash`), contains a `..` traversal segment (`DirectoryTraversal`), fails glob
/// compilation (`InvalidGlob`), contains an empty or unknown `file-type:` or `semantic-class:`
/// slug, contains an invalid `match-shebang:` modifier, or contains an empty or syntactically
/// invalid content matcher.
pub fn compile_path_policy_entry(
    entry: &PathPolicyEntry,
) -> Result<CompiledPathPolicyRule, PathPolicyEntryError> {
    compile_entry_impl(
        entry,
        Some(FileTypeCatalog::embedded()),
        Some(SemanticClassCatalog::embedded()),
    )
}

/// Validates and compiles a [`PathPolicyEntry`] against `catalog` (and the built-in
/// [`SemanticClassCatalog`]), allowing scoped custom `file-type:` qualifiers (`SPEC.md` §7.5).
///
/// # Errors
///
/// Returns [`PathPolicyEntryError`] on any pattern, `file-type:`, `semantic-class:`, modifier, or
/// regex error.
pub fn compile_path_policy_entry_with_catalog(
    entry: &PathPolicyEntry,
    catalog: &FileTypeCatalog,
) -> Result<CompiledPathPolicyRule, PathPolicyEntryError> {
    compile_entry_impl(entry, Some(catalog), Some(SemanticClassCatalog::embedded()))
}

/// Validates and compiles a [`PathPolicyEntry`] against scoped `file_type_catalog` and
/// `semantic_class_catalog` (`SPEC.md` §7.5, §7.6).
///
/// # Errors
///
/// Returns [`PathPolicyEntryError`] on any pattern, `file-type:`, `semantic-class:`, modifier, or
/// regex error.
pub fn compile_path_policy_entry_with_catalogs(
    entry: &PathPolicyEntry,
    file_type_catalog: &FileTypeCatalog,
    semantic_class_catalog: &SemanticClassCatalog,
) -> Result<CompiledPathPolicyRule, PathPolicyEntryError> {
    compile_entry_impl(entry, Some(file_type_catalog), Some(semantic_class_catalog))
}

fn compile_entry_impl(
    entry: &PathPolicyEntry,
    file_type_catalog: Option<&FileTypeCatalog>,
    semantic_class_catalog: Option<&SemanticClassCatalog>,
) -> Result<CompiledPathPolicyRule, PathPolicyEntryError> {
    let trimmed = entry.pattern.trim();
    if trimmed.is_empty() {
        return Err(PathPolicyEntryError::EmptyPattern);
    }

    let selector = if trimmed == "all" {
        PathPolicySelector::All
    } else {
        if let Some((modifier, value)) = detect_misplaced_modifier_prefix(trimmed) {
            return Err(PathPolicyEntryError::MisplacedModifierPrefix {
                action: entry.action,
                pattern: trimmed.to_string(),
                modifier,
                value,
            });
        }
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

    if let Some(cat) = file_type_catalog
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

    if let Some(classes) = &entry.semantic_classes {
        if let Some(sem_cat) = semantic_class_catalog {
            sem_cat.validate_semantic_class_list(classes)?;
        } else if classes.is_empty() || classes.iter().any(|s| s.trim().is_empty()) {
            return Err(PathPolicyEntryError::EmptySemanticClass);
        }
        if entry.content_class == Some(ContentClass::Binary) {
            return Err(PathPolicyEntryError::UnsatisfiableBinarySemanticClass);
        }
    }

    Ok(CompiledPathPolicyRule {
        action: entry.action,
        selector,
        file_types: entry.file_types.clone(),
        match_shebang: entry.match_shebang.clone(),
        content_class: entry.content_class,
        content_matcher,
        semantic_classes: entry.semantic_classes.clone(),
    })
}

const MISPLACED_MODIFIER_PREFIXES: &[(&str, &str)] = &[
    ("file-type:", "file-type"),
    ("semantic-class:", "semantic-class"),
    ("content-class:", "content-class"),
    ("match-str:", "match-str"),
    ("match-regex:", "match-regex"),
    ("match-re:", "match-regex"),
    ("match-shebang:", "match-shebang"),
];

fn detect_misplaced_modifier_prefix(pattern: &str) -> Option<(&'static str, String)> {
    let lower = pattern.to_ascii_lowercase();
    for &(prefix, canonical_modifier) in MISPLACED_MODIFIER_PREFIXES {
        if lower.starts_with(prefix) {
            let value = pattern[prefix.len()..].trim().to_string();
            return Some((canonical_modifier, value));
        }
    }
    None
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

    #[test]
    fn rejects_all_misplaced_modifier_prefixes_case_insensitively() {
        let cases = [
            ("allow", "file-type:rust", "file-type", "rust"),
            ("deny", "File-Type: rust", "file-type", "rust"),
            (
                "allow",
                "semantic-class:doc:readme",
                "semantic-class",
                "doc:readme",
            ),
            ("allow", "content-class:text", "content-class", "text"),
            ("deny", "match-str://", "match-str", "//"),
            ("allow", "match-regex:^fn\\s+", "match-regex", "^fn\\s+"),
            ("deny", "match-re:^TODO", "match-regex", "^TODO"),
            ("allow", "match-shebang:python", "match-shebang", "python"),
            ("allow", "file-type:", "file-type", ""),
        ];

        for (action_key, pattern, expected_modifier, expected_value) in cases {
            let expected_action = if action_key == "allow" {
                PolicyAction::Allow
            } else {
                PolicyAction::Deny
            };
            let yaml: Value =
                serde_yaml::from_str(&format!("{action_key}: '{pattern}'\n")).expect("yaml");
            assert_eq!(
                parse_trigger_policy_entry(&yaml),
                Err(PathPolicyEntryError::MisplacedModifierPrefix {
                    action: expected_action,
                    pattern: pattern.to_string(),
                    modifier: expected_modifier,
                    value: expected_value.to_string(),
                }),
                "failed for {action_key}: {pattern}"
            );
        }
    }

    #[test]
    fn allows_normal_paths_containing_modifier_words_without_prefix_colon() {
        for pattern in ["src/file-type.rs", "file-type/rust.rs", "docs/match-re.md"] {
            let yaml: Value = serde_yaml::from_str(&format!("allow: \"{pattern}\"\n")).expect("y");
            assert!(
                parse_trigger_policy_entry(&yaml).is_ok(),
                "normal path {pattern} should be accepted"
            );
        }
    }
}
