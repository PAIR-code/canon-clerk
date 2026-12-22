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

//! Built-in declarative `semantic-class:` catalog (`canons/semantic-classes.yaml`, `SPEC.md` §4.2.3).

use super::file_type::levenshtein;
use super::path_chain::PathPolicyEntryError;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::LazyLock;

/// Build-time embedded YAML source of the authoritative built-in `semantic-class:` catalog.
pub const EMBEDDED_SEMANTIC_CLASSES_YAML: &str =
    include_str!("../../../../canons/semantic-classes.yaml");

#[allow(
    clippy::expect_used,
    reason = "Compile-time embedded canons/semantic-classes.yaml is validated by unit tests"
)]
static EMBEDDED_CATALOG: LazyLock<SemanticClassCatalog> = LazyLock::new(|| {
    SemanticClassCatalog::parse(EMBEDDED_SEMANTIC_CLASSES_YAML)
        .expect("embedded canons/semantic-classes.yaml must be valid")
});

/// Single declarative semantic class entry from `canons/semantic-classes.yaml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticClassDefinition {
    /// Canonical `<axis>:<slug>` identifier (e.g., `"audience:ai"`, `"diataxis:tutorial"`).
    pub slug: String,
    /// Concise, high-salience description used for documentation, diagnostics, and synthesizing
    /// the discriminative yes/no `Noul` prompt evaluated by `classify`.
    pub description: String,
}

/// Error returned while parsing a `semantic-classes.yaml` catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticClassCatalogError {
    /// Actionable human-readable failure description.
    pub message: String,
}

impl fmt::Display for SemanticClassCatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SemanticClassCatalogError {}

/// Immutable catalog of canonical `semantic-class:` definitions and validator aliases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticClassCatalog {
    classes: BTreeMap<String, SemanticClassDefinition>,
    aliases: BTreeMap<String, String>,
}

impl SemanticClassCatalog {
    /// Returns the compile-time embedded built-in `semantic-class:` catalog.
    #[must_use]
    pub fn embedded() -> &'static Self {
        &EMBEDDED_CATALOG
    }

    /// Parses a YAML 1.2 `semantic-classes.yaml` catalog (built-in catalog schema where top-level
    /// `semantic-classes:` is required).
    ///
    /// # Errors
    ///
    /// Returns [`SemanticClassCatalogError`] if the YAML is malformed, contains unrecognized
    /// top-level keys, declares invalid slug or alias syntax, provides empty/non-string descriptions,
    /// declares an alias colliding with a canonical slug, or declares aliases targeting unknown slugs.
    pub fn parse(yaml: &str) -> Result<Self, SemanticClassCatalogError> {
        let base = Self {
            classes: BTreeMap::new(),
            aliases: BTreeMap::new(),
        };
        let (merged, _) = base.extend_inner(yaml, true)?;
        Ok(merged)
    }

    /// Merges a scoped `<scope>/.canons/semantic-classes.yaml` layer on top of `self`, returning
    /// a new immutable [`SemanticClassCatalog`] (`SPEC.md` §7.6).
    ///
    /// Empty, comment-only, or alias-only files are valid. Built-in and ancestor-scope slugs and
    /// aliases in `self` are strictly immutable and cannot be shadowed.
    ///
    /// # Errors
    ///
    /// Returns [`SemanticClassCatalogError`] on malformed YAML, unrecognized top-level keys,
    /// invalid slug or alias syntax, empty/non-string descriptions, shadowing any existing slug or
    /// alias, local alias/slug collisions, or aliases targeting unknown slugs.
    pub fn extend(&self, raw_yaml: &str) -> Result<Self, SemanticClassCatalogError> {
        let (merged, _) = self.extend_inner(raw_yaml, false)?;
        Ok(merged)
    }

    /// Merges a scoped `<scope>/.canons/semantic-classes.yaml` layer on top of `self`, returning
    /// both the merged catalog and the sorted list of canonical slugs newly added by this layer.
    pub(super) fn extend_with_added_slugs(
        &self,
        raw_yaml: &str,
    ) -> Result<(Self, Vec<String>), SemanticClassCatalogError> {
        self.extend_inner(raw_yaml, false)
    }

    fn extend_inner(
        &self,
        yaml: &str,
        require_classes_key: bool,
    ) -> Result<(Self, Vec<String>), SemanticClassCatalogError> {
        let raw: Value = serde_yaml::from_str(yaml).map_err(|err| SemanticClassCatalogError {
            message: format!("invalid semantic-classes.yaml YAML: {err}"),
        })?;
        if raw.is_null() {
            if require_classes_key {
                return Err(SemanticClassCatalogError {
                    message: "semantic-classes.yaml root must be a YAML mapping".to_string(),
                });
            }
            return Ok((self.clone(), Vec::new()));
        }
        let Some(root) = raw.as_mapping() else {
            return Err(SemanticClassCatalogError {
                message: "semantic-classes.yaml root must be a YAML mapping".to_string(),
            });
        };

        validate_top_level_keys(root)?;
        let (classes, added_slugs) =
            self.parse_semantic_classes_section(root, require_classes_key)?;
        let aliases = self.parse_aliases_section(root, &classes)?;

        Ok((Self { classes, aliases }, added_slugs))
    }

    fn parse_semantic_classes_section(
        &self,
        root: &Mapping,
        require_classes_key: bool,
    ) -> Result<(BTreeMap<String, SemanticClassDefinition>, Vec<String>), SemanticClassCatalogError>
    {
        let mut classes = self.classes.clone();
        let mut added_slugs = Vec::new();
        match root.get(Value::String("semantic-classes".to_string())) {
            None => {
                if require_classes_key {
                    return Err(SemanticClassCatalogError {
                        message:
                            "semantic-classes.yaml must declare top-level 'semantic-classes:' mapping"
                                .to_string(),
                    });
                }
            }
            Some(Value::Null) if !require_classes_key => {}
            Some(classes_val) => {
                let Some(classes_map) = classes_val.as_mapping() else {
                    return Err(SemanticClassCatalogError {
                        message: "'semantic-classes:' must be a YAML mapping".to_string(),
                    });
                };
                for (k, v) in classes_map {
                    let Some(slug) = k.as_str() else {
                        return Err(SemanticClassCatalogError {
                            message: "semantic-class slug keys must be strings".to_string(),
                        });
                    };
                    if !is_valid_semantic_class_slug(slug) {
                        return Err(SemanticClassCatalogError {
                            message: format!(
                                "invalid semantic-class slug '{slug}' (expected lowercase '<axis>:<slug>' using [a-z0-9-])"
                            ),
                        });
                    }
                    if self.classes.contains_key(slug) {
                        return Err(SemanticClassCatalogError {
                            message: format!(
                                "semantic-class slug '{slug}' shadows an immutable built-in or ancestor-scope semantic-class"
                            ),
                        });
                    }
                    if self.aliases.contains_key(slug) {
                        return Err(SemanticClassCatalogError {
                            message: format!(
                                "semantic-class slug '{slug}' shadows an immutable built-in or ancestor-scope alias"
                            ),
                        });
                    }
                    let Some(description) = v.as_str().map(str::trim).filter(|s| !s.is_empty())
                    else {
                        return Err(SemanticClassCatalogError {
                            message: format!(
                                "semantic-class '{slug}' must map to a non-empty description string"
                            ),
                        });
                    };
                    classes.insert(
                        slug.to_string(),
                        SemanticClassDefinition {
                            slug: slug.to_string(),
                            description: description.to_string(),
                        },
                    );
                    added_slugs.push(slug.to_string());
                }
            }
        }
        added_slugs.sort();
        Ok((classes, added_slugs))
    }

    fn parse_aliases_section(
        &self,
        root: &Mapping,
        classes: &BTreeMap<String, SemanticClassDefinition>,
    ) -> Result<BTreeMap<String, String>, SemanticClassCatalogError> {
        let mut aliases = self.aliases.clone();
        match root.get(Value::String("aliases".to_string())) {
            None | Some(Value::Null) => {}
            Some(aliases_val) => {
                let Some(aliases_map) = aliases_val.as_mapping() else {
                    return Err(SemanticClassCatalogError {
                        message: "'aliases:' must be a YAML mapping".to_string(),
                    });
                };
                for (k, v) in aliases_map {
                    let (Some(alias), Some(target)) = (k.as_str(), v.as_str()) else {
                        return Err(SemanticClassCatalogError {
                            message:
                                "'aliases:' entries must map string alias to string canonical slug"
                                    .to_string(),
                        });
                    };
                    if !is_valid_semantic_class_alias(alias) {
                        return Err(SemanticClassCatalogError {
                            message: format!(
                                "invalid semantic-class alias '{alias}' (expected lowercase '<slug>' or '<axis>:<slug>' using [a-z0-9-])"
                            ),
                        });
                    }
                    if self.classes.contains_key(alias) {
                        return Err(SemanticClassCatalogError {
                            message: format!(
                                "alias '{alias}' shadows an immutable built-in or ancestor-scope semantic-class"
                            ),
                        });
                    }
                    if self.aliases.contains_key(alias) {
                        return Err(SemanticClassCatalogError {
                            message: format!(
                                "alias '{alias}' shadows an immutable built-in or ancestor-scope alias"
                            ),
                        });
                    }
                    if classes.contains_key(alias) {
                        return Err(SemanticClassCatalogError {
                            message: format!(
                                "alias '{alias}' collides with a canonical semantic-class slug in the same catalog"
                            ),
                        });
                    }
                    if !classes.contains_key(target) {
                        return Err(SemanticClassCatalogError {
                            message: format!(
                                "alias '{alias}' targets unknown semantic-class '{target}'"
                            ),
                        });
                    }
                    aliases.insert(alias.to_string(), target.to_string());
                }
            }
        }
        Ok(aliases)
    }

    /// Returns `true` when `slug` is a canonical semantic class in this catalog.
    #[must_use]
    pub fn contains(&self, slug: &str) -> bool {
        self.classes.contains_key(slug)
    }

    /// Looks up the definition for canonical `slug`, returning `None` if `slug` is not present in the catalog.
    #[must_use]
    pub fn get(&self, slug: &str) -> Option<&SemanticClassDefinition> {
        self.classes.get(slug)
    }

    /// Returns all canonical slugs in deterministic lexicographical order.
    pub fn slugs(&self) -> impl Iterator<Item = &str> {
        self.classes.keys().map(String::as_str)
    }

    /// Returns all canonical definitions in deterministic lexicographical order.
    pub fn definitions(&self) -> impl Iterator<Item = &SemanticClassDefinition> {
        self.classes.values()
    }

    /// Suggests the closest canonical semantic-class slug for an unrecognized `unknown` value,
    /// returning `None` when `unknown` is empty or no alias or edit-distance match is within threshold.
    #[must_use]
    pub fn suggest_slug(&self, unknown: &str) -> Option<&str> {
        let lower = unknown.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return None;
        }
        if let Some((slug, _)) = self.classes.get_key_value(&lower) {
            return Some(slug.as_str());
        }
        if let Some(target) = self.aliases.get(&lower) {
            return Some(target.as_str());
        }
        let mut best: Option<(&str, usize)> = None;
        for slug in self.classes.keys() {
            let dist = levenshtein(&lower, slug);
            if dist <= 3 && best.is_none_or(|(_, d)| dist < d) {
                best = Some((slug.as_str(), dist));
            }
        }
        best.map(|(slug, _)| slug)
    }

    /// Validates a parsed `semantic-class:` slug list against this catalog.
    ///
    /// # Errors
    ///
    /// Returns [`PathPolicyEntryError`] if the list is empty or contains any blank or unknown slug.
    pub fn validate_semantic_class_list(
        &self,
        slugs: &[String],
    ) -> Result<(), PathPolicyEntryError> {
        if slugs.is_empty() {
            return Err(PathPolicyEntryError::EmptySemanticClass);
        }
        for slug in slugs {
            let trimmed = slug.trim();
            if trimmed.is_empty() {
                return Err(PathPolicyEntryError::EmptySemanticClass);
            }
            if !self.contains(trimmed) {
                return Err(PathPolicyEntryError::UnknownSemanticClass {
                    slug: trimmed.to_string(),
                    suggestion: self.suggest_slug(trimmed).map(str::to_string),
                });
            }
        }
        Ok(())
    }
}

fn validate_top_level_keys(root: &Mapping) -> Result<(), SemanticClassCatalogError> {
    for key in root.keys() {
        let Some(key_str) = key.as_str() else {
            return Err(SemanticClassCatalogError {
                message: "semantic-classes.yaml top-level keys must be strings".to_string(),
            });
        };
        if !matches!(key_str, "semantic-classes" | "aliases") {
            return Err(SemanticClassCatalogError {
                message: format!(
                    "unrecognized top-level key '{key_str}' in semantic-classes.yaml (allowed: 'semantic-classes', 'aliases')"
                ),
            });
        }
    }
    Ok(())
}

fn is_valid_semantic_class_slug(slug: &str) -> bool {
    let Some((axis, name)) = slug.split_once(':') else {
        return false;
    };
    if name.contains(':') {
        return false;
    }
    is_valid_segment(axis) && is_valid_segment(name)
}

fn is_valid_semantic_class_alias(alias: &str) -> bool {
    is_valid_segment(alias) || is_valid_semantic_class_slug(alias)
}

fn is_valid_segment(seg: &str) -> bool {
    !seg.is_empty()
        && !seg.starts_with('-')
        && !seg.ends_with('-')
        && seg
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Parses an optional `semantic-class:` modifier from a `trigger-policy-chain` YAML entry mapping.
///
/// # Errors
///
/// Returns [`PathPolicyEntryError`] when `semantic-class:` is present with null, empty,
/// non-string, or whitespace-only values.
pub(super) fn parse_optional_semantic_classes(
    mapping: &Mapping,
) -> Result<Option<Vec<String>>, PathPolicyEntryError> {
    let Some(val) = mapping.get(Value::String("semantic-class".to_string())) else {
        return Ok(None);
    };
    let raw_list: Vec<String> = match val {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Err(PathPolicyEntryError::EmptySemanticClass);
            }
            vec![trimmed.to_string()]
        }
        Value::Sequence(items) => {
            if items.is_empty() {
                return Err(PathPolicyEntryError::EmptySemanticClass);
            }
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let Some(s) = item.as_str() else {
                    return Err(PathPolicyEntryError::InvalidSemanticClassValue);
                };
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    return Err(PathPolicyEntryError::EmptySemanticClass);
                }
                out.push(trimmed.to_string());
            }
            out
        }
        Value::Null => return Err(PathPolicyEntryError::EmptySemanticClass),
        _ => return Err(PathPolicyEntryError::InvalidSemanticClassValue),
    };
    Ok(Some(raw_list))
}

#[cfg(test)]
mod tests {
    use super::*;

    mod embedded_catalog {
        use super::*;

        #[test]
        fn embedded_catalog_loads_all_canonical_slugs() {
            let cat = SemanticClassCatalog::embedded();
            let expected = [
                "audience:ai",
                "audience:human",
                "diataxis:explanation",
                "diataxis:how-to",
                "diataxis:reference",
                "diataxis:tutorial",
                "doc:adr",
                "doc:index",
                "doc:plan",
                "doc:policy",
                "doc:rfc",
                "doc:roadmap",
                "doc:spec",
            ];
            let actual: Vec<&str> = cat.slugs().collect();
            assert_eq!(actual, expected);
            for slug in expected {
                let def = cat.get(slug).expect("slug must exist");
                assert!(!def.description.is_empty());
            }
        }
    }

    mod slug_suggestions {
        use super::*;

        #[test]
        fn embedded_catalog_suggests_aliases_and_typos() {
            let cat = SemanticClassCatalog::embedded();
            assert_eq!(cat.suggest_slug("tutorial"), Some("diataxis:tutorial"));
            assert_eq!(cat.suggest_slug("adr"), Some("doc:adr"));
            assert_eq!(cat.suggest_slug("readership:ai"), Some("audience:ai"));
            assert_eq!(cat.suggest_slug("overview"), Some("doc:index"));
            assert_eq!(cat.suggest_slug("index"), Some("doc:index"));
            assert_eq!(cat.suggest_slug("policy"), Some("doc:policy"));
            assert_eq!(cat.suggest_slug("plan"), Some("doc:plan"));
            assert_eq!(cat.suggest_slug("roadmap"), Some("doc:roadmap"));
            assert_eq!(cat.suggest_slug("DIATAXIS:HOW-TO"), Some("diataxis:how-to"));
            assert_eq!(
                cat.suggest_slug("diataxis:tutorail"),
                Some("diataxis:tutorial")
            );
            assert_eq!(cat.suggest_slug("completely-unrelated-xyz"), None);
        }
    }
}
