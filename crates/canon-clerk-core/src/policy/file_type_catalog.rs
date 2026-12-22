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

//! Declarative `file-types.yaml` catalog loader, DAG cycle detector, and chain-inferred
//! subsumption engine (`SPEC.md` §4.2.3).

use super::file_type::levenshtein;
use super::file_type_catalog_parse::{
    build_extension_index, detect_cycles, format_invalid_rule_error, infer_direct_subsumption,
    parse_aliases, parse_file_type_chains, validate_file_type_refs,
};
use super::path_chain::{CompiledPathPolicyRule, PathPolicyEntryError};
use serde_yaml::Value;
use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::sync::LazyLock;

/// Embedded base `file-type:` catalog (`canons/file-types.yaml`), immutable at runtime.
pub const EMBEDDED_FILE_TYPES_YAML: &str = include_str!("../../../../canons/file-types.yaml");

#[allow(
    clippy::expect_used,
    reason = "embedded canons/file-types.yaml is a compile-time constant verified by unit tests"
)]
static EMBEDDED_CATALOG: LazyLock<FileTypeCatalog> = LazyLock::new(|| {
    FileTypeCatalog::parse(EMBEDDED_FILE_TYPES_YAML)
        .expect("embedded canons/file-types.yaml must be valid and acyclic")
});

/// Errors encountered while parsing or validating a `file-types.yaml` catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileTypeCatalogError {
    /// Raw YAML failed to deserialize.
    Yaml(String),
    /// Top-level or section schema violation.
    InvalidSchema(String),
    /// Canonical `file-type` slug is empty or violates lowercase identifier rules.
    InvalidSlug(String),
    /// A policy entry within a `file-type` chain failed validation.
    InvalidRule {
        /// Slug owning the offending rule.
        slug: String,
        /// Zero-based index of the offending rule.
        index: usize,
        /// Underlying policy entry error.
        error: PathPolicyEntryError,
    },
    /// A `file-type:` reference inside a chain targets an undefined slug.
    UnknownFileTypeRef {
        /// Slug containing the dangling reference.
        slug: String,
        /// Unrecognized target slug.
        target: String,
    },
    /// A cycle exists in the `file-type:` dependency graph.
    Cycle {
        /// Ordered cycle path (e.g., `["a", "b", "a"]`).
        path: Vec<String>,
    },
    /// An entry in top-level `aliases:` is invalid, collides with a canonical slug, or targets an unknown slug.
    InvalidAlias {
        /// Offending alias key.
        alias: String,
        /// Human-readable reason.
        reason: String,
    },
    /// A scoped `file-types.yaml` attempted to redefine/shadow a built-in or ancestor slug or alias.
    ShadowedSlug {
        /// Offending slug key.
        slug: String,
        /// Origin where the slug or alias is already defined.
        defined_in: String,
    },
    /// A scoped `file-types.yaml` attempted to redefine/shadow a built-in or ancestor alias or slug.
    ShadowedAlias {
        /// Offending alias key.
        alias: String,
        /// Origin where the alias or slug is already defined.
        defined_in: String,
    },
}

impl fmt::Display for FileTypeCatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Yaml(msg) => write!(f, "invalid YAML in file-types catalog: {msg}"),
            Self::InvalidSchema(msg) => write!(f, "invalid file-types catalog schema: {msg}"),
            Self::InvalidSlug(slug) => write!(f, "invalid file-type slug `{slug}`"),
            Self::InvalidRule { slug, index, error } => {
                format_invalid_rule_error(f, slug, *index, error)
            }
            Self::UnknownFileTypeRef { slug, target } => {
                write!(
                    f,
                    "file-type `{slug}` references unknown file-type `{target}`"
                )
            }
            Self::Cycle { path } => {
                write!(
                    f,
                    "cyclic file-type dependency detected: {}",
                    path.join(" -> ")
                )
            }
            Self::InvalidAlias { alias, reason } => {
                write!(f, "invalid file-type alias `{alias}`: {reason}")
            }
            Self::ShadowedSlug { slug, defined_in } => {
                write!(
                    f,
                    "file-type slug `{slug}` cannot shadow existing definition in {defined_in}"
                )
            }
            Self::ShadowedAlias { alias, defined_in } => {
                write!(
                    f,
                    "file-type alias `{alias}` cannot shadow existing definition in {defined_in}"
                )
            }
        }
    }
}

impl std::error::Error for FileTypeCatalogError {}

/// Source descriptor for extending a [`FileTypeCatalog`] with a scoped `<scope>/.canons/file-types.yaml` layer.
#[derive(Debug, Clone, Copy)]
pub struct FileTypeLayer<'a> {
    /// Enclosing monorepo scope prefix for defining-scope glob anchoring, or `None` for the repository root.
    pub defining_scope: Option<&'a Path>,
    /// Workspace-relative file path reported in shadowing diagnostics.
    pub origin_path: &'a Path,
    /// Raw UTF-8 YAML source of the `<scope>/.canons/file-types.yaml` document.
    pub raw_yaml: &'a str,
}

/// Compiled rule chain paired with its defining scope (`None` for built-in or repository root).
#[derive(Debug, Clone)]
pub(super) struct ScopedFileTypeChain {
    pub(super) defining_scope: Option<String>,
    pub(super) rules: Vec<CompiledPathPolicyRule>,
}

/// Compiled, validated, acyclic `file-type:` catalog with chain-inferred subsumption and extension index.
#[derive(Debug, Clone)]
pub struct FileTypeCatalog {
    chains: BTreeMap<String, ScopedFileTypeChain>,
    aliases: BTreeMap<String, String>,
    slug_origins: BTreeMap<String, String>,
    alias_origins: BTreeMap<String, String>,
    direct_subsumed: BTreeMap<String, Vec<String>>,
    extension_index: BTreeMap<String, String>,
}

impl FileTypeCatalog {
    /// Returns the immutable, build-time embedded base `file-type:` catalog.
    pub fn embedded() -> &'static Self {
        &EMBEDDED_CATALOG
    }

    /// Parses, validates, and compiles a `file-types.yaml` document.
    ///
    /// # Errors
    ///
    /// Returns [`FileTypeCatalogError`] when:
    /// - Raw YAML deserialization fails (`Yaml`).
    /// - The root mapping, top-level keys, `file-types` entries, or `aliases` section violate the schema (`InvalidSchema`).
    /// - Any canonical `file-type` slug violates lowercase identifier syntax (`InvalidSlug`).
    /// - Any policy entry within a `file-type` chain fails parsing or glob/regex compilation (`InvalidRule`).
    /// - A `file-type:` reference targets an undefined slug (`UnknownFileTypeRef`).
    /// - The `file-type:` reference graph contains a cycle (`Cycle`).
    /// - An alias key is invalid, collides with a canonical slug, or targets an unknown slug (`InvalidAlias`).
    pub fn parse(raw_yaml: &str) -> Result<Self, FileTypeCatalogError> {
        let doc: Value = serde_yaml::from_str(raw_yaml)
            .map_err(|e| FileTypeCatalogError::Yaml(e.to_string()))?;
        let Some(root) = doc.as_mapping() else {
            return Err(FileTypeCatalogError::InvalidSchema(
                "root document must be a YAML mapping".to_string(),
            ));
        };

        for key in root.keys() {
            let Some(k) = key.as_str() else {
                return Err(FileTypeCatalogError::InvalidSchema(
                    "top-level keys must be strings".to_string(),
                ));
            };
            if !matches!(k, "file-types" | "aliases") {
                return Err(FileTypeCatalogError::InvalidSchema(format!(
                    "unknown top-level key `{k}` (expected `file-types` and optional `aliases`)"
                )));
            }
        }

        let raw_chains = parse_file_type_chains(root, true)?;
        let chains: BTreeMap<String, ScopedFileTypeChain> = raw_chains
            .into_iter()
            .map(|(slug, rules)| {
                (
                    slug,
                    ScopedFileTypeChain {
                        defining_scope: None,
                        rules,
                    },
                )
            })
            .collect();
        validate_file_type_refs(&chains)?;
        detect_cycles(&chains)?;
        let aliases = parse_aliases(root, &chains, None)?;
        let slug_origins = chains
            .keys()
            .map(|slug| (slug.clone(), "built-in catalog".to_string()))
            .collect();
        let alias_origins = aliases
            .keys()
            .map(|alias| (alias.clone(), "built-in catalog".to_string()))
            .collect();
        let direct_subsumed = infer_direct_subsumption(&chains);
        let extension_index = build_extension_index(&chains);

        Ok(Self {
            chains,
            aliases,
            slug_origins,
            alias_origins,
            direct_subsumed,
            extension_index,
        })
    }

    /// Extends this catalog downward with a scoped `<scope>/.canons/file-types.yaml` [`FileTypeLayer`]
    /// (`SPEC.md` §7.5), enforcing non-shadowing across both slugs and aliases, defining-scope
    /// glob anchoring, cross-scope reference validity, and DAG acyclicity.
    ///
    /// When `layer.defining_scope` is `None`, path globs anchor at the repository root (`""`).
    /// Empty or comment-only YAML documents (and empty `file-types:`/`aliases:` mappings) are
    /// valid no-ops that return a clone of `self`.
    ///
    /// # Errors
    ///
    /// Returns [`FileTypeCatalogError`] on YAML, schema, slug/alias syntax, shadowing,
    /// unknown-reference, or cycle violations.
    pub fn extend(&self, layer: FileTypeLayer<'_>) -> Result<Self, FileTypeCatalogError> {
        let doc: Value = serde_yaml::from_str(layer.raw_yaml)
            .map_err(|e| FileTypeCatalogError::Yaml(e.to_string()))?;
        if doc.is_null() {
            return Ok(self.clone());
        }
        let Some(root) = doc.as_mapping() else {
            return Err(FileTypeCatalogError::InvalidSchema(
                "root document must be a YAML mapping".to_string(),
            ));
        };

        for key in root.keys() {
            let Some(k) = key.as_str() else {
                return Err(FileTypeCatalogError::InvalidSchema(
                    "top-level keys must be strings".to_string(),
                ));
            };
            if !matches!(k, "file-types" | "aliases") {
                return Err(FileTypeCatalogError::InvalidSchema(format!(
                    "unknown top-level key `{k}` (expected `file-types` and optional `aliases`)"
                )));
            }
        }

        let local_chains = parse_file_type_chains(root, false)?;
        let mut chains = self.chains.clone();
        let mut slug_origins = self.slug_origins.clone();
        let origin_label = layer.origin_path.to_string_lossy();
        let normalized_scope = layer
            .defining_scope
            .map(|p| p.to_string_lossy().trim().to_string())
            .filter(|s| !s.is_empty());

        for (slug, rules) in local_chains {
            if let Some(existing_origin) = self.slug_origins.get(&slug) {
                return Err(FileTypeCatalogError::ShadowedSlug {
                    slug,
                    defined_in: existing_origin.clone(),
                });
            }
            if let Some(existing_origin) = self.alias_origins.get(&slug) {
                return Err(FileTypeCatalogError::ShadowedSlug {
                    slug,
                    defined_in: existing_origin.clone(),
                });
            }
            slug_origins.insert(slug.clone(), origin_label.to_string());
            chains.insert(
                slug,
                ScopedFileTypeChain {
                    defining_scope: normalized_scope.clone(),
                    rules,
                },
            );
        }

        validate_file_type_refs(&chains)?;
        detect_cycles(&chains)?;

        let local_aliases = parse_aliases(root, &chains, Some(self))?;
        let mut aliases = self.aliases.clone();
        let mut alias_origins = self.alias_origins.clone();
        for (alias, target) in local_aliases {
            alias_origins.insert(alias.clone(), origin_label.to_string());
            aliases.insert(alias, target);
        }

        let direct_subsumed = infer_direct_subsumption(&chains);
        let extension_index = build_extension_index(&chains);

        Ok(Self {
            chains,
            aliases,
            slug_origins,
            alias_origins,
            direct_subsumed,
            extension_index,
        })
    }

    /// Returns `true` when `slug` exists in this catalog.
    pub fn contains(&self, slug: &str) -> bool {
        self.chains.contains_key(slug)
    }

    /// Returns the canonical slug matching `slug` (for `'static` borrowing from the built-in catalog).
    pub fn get_slug(&self, slug: &str) -> Option<&str> {
        self.chains.get_key_value(slug).map(|(k, _)| k.as_str())
    }

    /// Iterates over all canonical slugs in lexicographical order.
    pub fn slugs(&self) -> impl Iterator<Item = &str> {
        self.chains.keys().map(String::as_str)
    }

    /// Looks up a curated alias target in `aliases:`.
    pub fn alias_target(&self, alias: &str) -> Option<&str> {
        self.aliases.get(alias).map(String::as_str)
    }

    /// Looks up the canonical slug owning a lowercase file extension (e.g., `"rs"` → `"rust"`).
    pub fn lookup_extension(&self, lower_ext: &str) -> Option<&str> {
        self.extension_index.get(lower_ext).map(String::as_str)
    }

    /// Returns `true` when `ancestor` equals `descendant` or transitively subsumes `descendant`
    /// via unconditional `allow: all` `file-type:` edges (prior to any `deny`).
    pub fn subsumes(&self, ancestor: &str, descendant: &str) -> bool {
        if ancestor == descendant {
            return true;
        }
        let Some(children) = self.direct_subsumed.get(ancestor) else {
            return false;
        };
        children
            .iter()
            .any(|child| self.subsumes(child, descendant))
    }

    /// Returns `true` when every tag in `later` is subsumed by at least one tag in `earlier`,
    /// and `false` otherwise (including when `later` is empty).
    pub fn subsumes_set(&self, earlier: &[String], later: &[String]) -> bool {
        !later.is_empty()
            && later
                .iter()
                .all(|l| earlier.iter().any(|e| self.subsumes(e, l)))
    }

    /// Returns a suggested canonical `file-type` slug from this catalog for an unknown input
    /// (via case normalization, curated aliases, or Levenshtein edit distance ≤ 2), or `None`
    /// when no close canonical match exists (including for `"text"` and `"binary"`).
    pub fn suggest_slug(&self, unknown: &str) -> Option<&str> {
        let lower = unknown.trim().to_ascii_lowercase();
        if matches!(lower.as_str(), "text" | "binary") {
            return None;
        }
        if let Some(slug) = self.get_slug(&lower) {
            return Some(slug);
        }
        if let Some(target) = self.alias_target(&lower) {
            return Some(target);
        }
        let mut best: Option<(&str, usize)> = None;
        for slug in self.slugs() {
            let dist = levenshtein(&lower, slug);
            if dist <= 2 && best.is_none_or(|(_, best_d)| dist < best_d) {
                best = Some((slug, dist));
            }
        }
        best.map(|(slug, _)| slug)
    }

    /// Validates that every slug in `tags` is non-empty and exists in this catalog.
    ///
    /// # Errors
    ///
    /// Returns [`PathPolicyEntryError::EmptyFileType`] if `tags` is empty or contains a blank
    /// entry, or [`PathPolicyEntryError::UnknownFileType`] if any slug is absent from this catalog.
    pub fn validate_file_type_list(&self, tags: &[String]) -> Result<(), PathPolicyEntryError> {
        if tags.is_empty() {
            return Err(PathPolicyEntryError::EmptyFileType);
        }
        for tag in tags {
            let trimmed = tag.trim();
            if trimmed.is_empty() {
                return Err(PathPolicyEntryError::EmptyFileType);
            }
            if !self.contains(trimmed) {
                return Err(PathPolicyEntryError::UnknownFileType {
                    slug: trimmed.to_string(),
                    suggestion: self.suggest_slug(trimmed).map(ToOwned::to_owned),
                });
            }
        }
        Ok(())
    }

    /// Returns deduplicated canonical `file-type` slugs in brace-expansion order when `pattern`
    /// is a pure extension glob (e.g., `**/*.rs`, `src/**/*.{ts,tsx}`) whose extensions all map
    /// to known slugs in this catalog, or `None` when `pattern` is not a pure extension glob or
    /// any extension is unrecognized.
    pub fn infer_glob_file_types(&self, pattern: &str) -> Option<Vec<String>> {
        let basename = pattern.rsplit('/').next()?;
        let (_, ext_part) = basename.rsplit_once('.')?;
        let exts: Vec<&str> =
            if let Some(inner) = ext_part.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                if inner.contains('{') || inner.contains('}') {
                    return None;
                }
                inner.split(',').collect()
            } else {
                vec![ext_part]
            };
        if exts.is_empty() {
            return None;
        }
        let mut slugs = Vec::with_capacity(exts.len());
        for ext in exts {
            if ext.is_empty() || !ext.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return None;
            }
            let slug = self.lookup_extension(&ext.to_ascii_lowercase())?;
            if !slugs.iter().any(|s| s == slug) {
                slugs.push(slug.to_string());
            }
        }
        Some(slugs)
    }

    /// Returns `true` when `pattern` unconditionally targets files classified as `ci-config`,
    /// and `false` otherwise.
    pub fn glob_implies_ci_config(&self, pattern: &str) -> bool {
        let trimmed = pattern.trim().trim_start_matches("./");
        if trimmed == "**/Jenkinsfile" {
            return true;
        }
        if trimmed.contains(['*', '?', '[', '{']) {
            return false;
        }
        self.matches_tags(trimmed, &["ci-config".to_string()], &mut || None)
    }

    /// Returns the compiled scoped chain for `slug`, if defined in this catalog.
    pub(super) fn chain_for(&self, slug: &str) -> Option<&ScopedFileTypeChain> {
        self.chains.get(slug)
    }

    pub(super) fn slug_origin(&self, slug: &str) -> Option<&str> {
        self.slug_origins.get(slug).map(String::as_str)
    }

    pub(super) fn alias_origin(&self, alias: &str) -> Option<&str> {
        self.alias_origins.get(alias).map(String::as_str)
    }
}
