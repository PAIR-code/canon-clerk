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

//! Scoped workspace `<scope>/.canons/semantic-classes.yaml` discovery, downward visibility
//! merging, and per-scope / per-exhibit [`SemanticClassCatalog`] resolution
//! (`SPEC.md` §7.6, `docs/architecture/policy.md` §6).

use super::semantic_class_catalog::SemanticClassCatalog;
use super::{PolicyError, PolicyFilePathKind};
use crate::canon::{Canon, CanonSourceKind};
use crate::discover::glob_matcher::normalize_workspace_path;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Canonical filename for declarative scoped semantic-class catalog files (`SPEC.md` §7.6).
pub const SEMANTIC_CLASSES_FILENAME: &str = "semantic-classes.yaml";

/// Classifies a workspace-relative POSIX path as a direct `<scope>/.canons/semantic-classes.yaml`,
/// an ignored nested `semantic-classes.yaml` inside a `.canons/` subdirectory, or an unrelated
/// file (`SPEC.md` §7.6).
pub fn classify_semantic_classes_file_path(rel_path: impl AsRef<Path>) -> PolicyFilePathKind {
    let raw = rel_path.as_ref().to_string_lossy();
    let Ok(normalized) = normalize_workspace_path(&raw) else {
        return PolicyFilePathKind::Other;
    };
    let segments: Vec<&str> = normalized.split('/').filter(|s| !s.is_empty()).collect();
    if segments.last().copied() != Some(SEMANTIC_CLASSES_FILENAME) {
        return PolicyFilePathKind::Other;
    }

    let Some(first_canons_idx) = segments.iter().position(|&seg| seg == ".canons") else {
        return PolicyFilePathKind::Other;
    };

    if first_canons_idx + 2 == segments.len() {
        let scope = if first_canons_idx == 0 {
            None
        } else {
            Some(segments[..first_canons_idx].join("/"))
        };
        PolicyFilePathKind::Direct { scope }
    } else {
        PolicyFilePathKind::Nested
    }
}

/// Returns `true` when `rel_path` is a canonical direct-child
/// `<scope>/.canons/semantic-classes.yaml` path, and `false` otherwise.
pub fn is_direct_semantic_classes_file_path(rel_path: impl AsRef<Path>) -> bool {
    matches!(
        classify_semantic_classes_file_path(rel_path),
        PolicyFilePathKind::Direct { .. }
    )
}

/// Returns all ignored nested `semantic-classes.yaml` paths inside `.canons/` subdirectories in
/// ascending lexicographical order.
pub fn detect_nested_semantic_classes_files<I, P>(existing_files: I) -> Vec<PathBuf>
where
    I: IntoIterator<Item = P>,
    P: AsRef<Path>,
{
    let mut nested: Vec<PathBuf> = existing_files
        .into_iter()
        .filter(|path| {
            matches!(
                classify_semantic_classes_file_path(path.as_ref()),
                PolicyFilePathKind::Nested
            )
        })
        .map(|path| path.as_ref().to_path_buf())
        .collect();
    nested.sort();
    nested
}

/// Compiled workspace registry of scoped `<scope>/.canons/semantic-classes.yaml` catalogs merged
/// downward on top of a base [`SemanticClassCatalog`] (by default [`SemanticClassCatalog::embedded`])
/// (`SPEC.md` §7.6).
#[derive(Debug, Clone)]
pub struct WorkspaceSemanticClassRegistry {
    base: SemanticClassCatalog,
    semantic_class_files: Vec<PathBuf>,
    scope_catalogs: BTreeMap<Option<String>, SemanticClassCatalog>,
    slug_origins: BTreeMap<String, Vec<PathBuf>>,
}

impl Default for WorkspaceSemanticClassRegistry {
    fn default() -> Self {
        Self::with_base(SemanticClassCatalog::embedded().clone())
    }
}

impl WorkspaceSemanticClassRegistry {
    /// Creates an empty registry backed by an explicit base [`SemanticClassCatalog`] (useful for
    /// out-of-band calibration sweeps).
    #[must_use]
    pub fn with_base(base: SemanticClassCatalog) -> Self {
        Self {
            base,
            semantic_class_files: Vec::new(),
            scope_catalogs: BTreeMap::new(),
            slug_origins: BTreeMap::new(),
        }
    }

    /// Compiles and validates all direct `<scope>/.canons/semantic-classes.yaml` files in
    /// `raw_files` top-down (root first, then by scope depth) on top of
    /// [`SemanticClassCatalog::embedded`], enforcing non-shadowing, syntax, and alias validity.
    ///
    /// # Errors
    ///
    /// Returns [`PolicyError::InvalidPolicyFile`] (mapped to CLI exit code `2`) if any discovered
    /// `semantic-classes.yaml` violates schema, syntax, non-shadowing, or alias rules.
    pub fn compile<K, V>(raw_files: &BTreeMap<K, V>) -> Result<Self, PolicyError>
    where
        K: AsRef<Path>,
        V: AsRef<str>,
    {
        Self::compile_with_base(SemanticClassCatalog::embedded().clone(), raw_files)
    }

    /// Compiles and validates all direct `<scope>/.canons/semantic-classes.yaml` files in
    /// `raw_files` top-down on top of an explicit `base` [`SemanticClassCatalog`].
    ///
    /// # Errors
    ///
    /// Returns [`PolicyError::InvalidPolicyFile`] (mapped to CLI exit code `2`) if any discovered
    /// `semantic-classes.yaml` violates schema, syntax, non-shadowing, or alias rules.
    pub fn compile_with_base<K, V>(
        base: SemanticClassCatalog,
        raw_files: &BTreeMap<K, V>,
    ) -> Result<Self, PolicyError>
    where
        K: AsRef<Path>,
        V: AsRef<str>,
    {
        let mut entries: Vec<(Option<String>, &Path, &str)> = Vec::new();
        let mut semantic_class_files = Vec::new();

        for (path, raw_yaml) in raw_files {
            let path_ref = path.as_ref();
            if let PolicyFilePathKind::Direct { scope } =
                classify_semantic_classes_file_path(path_ref)
            {
                semantic_class_files.push(path_ref.to_path_buf());
                entries.push((scope, path_ref, raw_yaml.as_ref()));
            }
        }
        semantic_class_files.sort();

        entries.sort_by(|(scope_a, path_a, _), (scope_b, path_b, _)| {
            scope_depth(scope_a.as_deref())
                .cmp(&scope_depth(scope_b.as_deref()))
                .then_with(|| scope_a.cmp(scope_b))
                .then_with(|| path_a.cmp(path_b))
        });

        let mut scope_catalogs: BTreeMap<Option<String>, SemanticClassCatalog> = BTreeMap::new();
        let mut slug_origins: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        for (scope, path, raw_yaml) in entries {
            let parent_catalog = find_ancestor_catalog(&scope_catalogs, &base, scope.as_deref());
            let (merged, added_slugs) =
                parent_catalog
                    .extend_with_added_slugs(raw_yaml)
                    .map_err(|err| PolicyError::InvalidPolicyFile {
                        path: path.to_string_lossy().into_owned(),
                        message: err.to_string(),
                    })?;
            for slug in added_slugs {
                let origins = slug_origins.entry(slug).or_default();
                origins.push(path.to_path_buf());
                origins.sort();
                origins.dedup();
            }
            scope_catalogs.insert(scope, merged);
        }

        Ok(Self {
            base,
            semantic_class_files,
            scope_catalogs,
            slug_origins,
        })
    }

    /// Returns workspace-relative paths of all compiled direct
    /// `<scope>/.canons/semantic-classes.yaml` files in ascending lexicographical order.
    #[must_use]
    pub fn semantic_class_files(&self) -> &[PathBuf] {
        &self.semantic_class_files
    }

    /// Resolves the [`SemanticClassCatalog`] visible to canons at `scope`, walking
    /// `[scope -> parent -> ... -> root]` and falling back to the base catalog.
    ///
    /// When `scope` is `None` (or empty), resolves directly at the repository root
    /// (`.canons/semantic-classes.yaml` if present, otherwise the base catalog).
    #[must_use]
    pub fn catalog_for_scope(&self, scope: Option<&Path>) -> &SemanticClassCatalog {
        let scope_cow = scope.map(|p| p.to_string_lossy());
        let normalized = scope_cow
            .as_deref()
            .map(str::trim)
            .map(|s| s.trim_matches('/'))
            .filter(|s| !s.is_empty());

        if let Some(mut cur) = normalized {
            loop {
                if let Some(cat) = self.scope_catalogs.get(&Some(cur.to_string())) {
                    return cat;
                }
                match cur.rsplit_once('/') {
                    Some((parent, _)) => cur = parent,
                    None => break,
                }
            }
        }
        self.scope_catalogs.get(&None).unwrap_or(&self.base)
    }

    /// Resolves the [`SemanticClassCatalog`] visible to `canon` (`SPEC.md` §7.6):
    /// - Embedded `standard:*` and `extended:*` canons always resolve against the immutable base
    ///   catalog alone.
    /// - Workspace canons and root-scoped `inline:*` canons resolve against their scope's catalog.
    #[must_use]
    pub fn catalog_for_canon(&self, canon: &Canon) -> &SemanticClassCatalog {
        if matches!(
            canon.source_kind,
            Some(CanonSourceKind::Standard | CanonSourceKind::Extended)
        ) {
            return &self.base;
        }
        self.catalog_for_scope(canon.scope.as_deref().map(Path::new))
    }

    /// Resolves the [`SemanticClassCatalog`] visible to an exhibit at workspace-relative POSIX
    /// `exhibit_path`, walking its enclosing directory chain `[dir -> parent -> ... -> root]`.
    #[must_use]
    pub fn catalog_for_exhibit(&self, exhibit_path: impl AsRef<Path>) -> &SemanticClassCatalog {
        let raw = exhibit_path.as_ref().to_string_lossy();
        let normalized = normalize_workspace_path(&raw)
            .unwrap_or_else(|_| raw.replace('\\', "/").trim_matches('/').to_string());
        let parent = normalized.rsplit_once('/').map(|(dir, _)| Path::new(dir));
        self.catalog_for_scope(parent)
    }

    /// Returns the lexicographically sorted workspace-relative
    /// `<scope>/.canons/semantic-classes.yaml` file paths that define `slug` anywhere in the
    /// workspace (for cold-read scope-visibility diagnostics), or `None` if `slug` is not defined
    /// in any discovered workspace semantic-class catalog.
    #[must_use]
    pub fn defining_files_for_slug(&self, slug: &str) -> Option<&[PathBuf]> {
        self.slug_origins.get(slug).map(Vec::as_slice)
    }
}

fn scope_depth(scope: Option<&str>) -> usize {
    match scope {
        None | Some("") => 0,
        Some(s) => s.split('/').count(),
    }
}

fn find_ancestor_catalog<'a>(
    compiled: &'a BTreeMap<Option<String>, SemanticClassCatalog>,
    base: &'a SemanticClassCatalog,
    scope: Option<&str>,
) -> &'a SemanticClassCatalog {
    if let Some(cur) = scope {
        let mut parent_opt = cur.rsplit_once('/').map(|(p, _)| p);
        while let Some(parent) = parent_opt {
            if let Some(cat) = compiled.get(&Some(parent.to_string())) {
                return cat;
            }
            parent_opt = parent.rsplit_once('/').map(|(p, _)| p);
        }
        if let Some(root_cat) = compiled.get(&None) {
            return root_cat;
        }
    }
    base
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canon::{ParseCanonOptions, parse_canon};

    fn sample_monorepo_registry() -> WorkspaceSemanticClassRegistry {
        let mut raw = BTreeMap::new();
        raw.insert(
            ".canons/semantic-classes.yaml".to_string(),
            r#"
semantic-classes:
  doc:postmortem: "Incident postmortem documenting timeline, root cause, and follow-up actions."
aliases:
  pm: doc:postmortem
  rfc-doc: doc:rfc
"#
            .to_string(),
        );
        raw.insert(
            "packages/api/.canons/semantic-classes.yaml".to_string(),
            r#"
semantic-classes:
  doc:runbook: "Backend API operational runbook with on-call procedures and alerting steps."
aliases:
  ops: doc:runbook
"#
            .to_string(),
        );
        raw.insert(
            "packages/web/.canons/semantic-classes.yaml".to_string(),
            r#"
semantic-classes:
  doc:runbook: "Frontend web release and CDN cache-invalidation runbook."
aliases:
  ops: doc:runbook
"#
            .to_string(),
        );
        WorkspaceSemanticClassRegistry::compile(&raw).expect("valid monorepo registry")
    }

    mod path_classification {
        use super::*;

        #[test]
        fn classifies_direct_nested_and_unrelated_paths() {
            assert_eq!(
                classify_semantic_classes_file_path(".canons/semantic-classes.yaml"),
                PolicyFilePathKind::Direct { scope: None }
            );
            assert_eq!(
                classify_semantic_classes_file_path("packages/api/.canons/semantic-classes.yaml"),
                PolicyFilePathKind::Direct {
                    scope: Some("packages/api".to_string())
                }
            );
            assert_eq!(
                classify_semantic_classes_file_path(".canons/security/semantic-classes.yaml"),
                PolicyFilePathKind::Nested
            );
            assert_eq!(
                classify_semantic_classes_file_path("semantic-classes.yaml"),
                PolicyFilePathKind::Other
            );
            assert_eq!(
                classify_semantic_classes_file_path(".canons/semantic-classes.yml"),
                PolicyFilePathKind::Other
            );

            let nested = detect_nested_semantic_classes_files([
                ".canons/semantic-classes.yaml",
                ".canons/security/semantic-classes.yaml",
                "packages/api/.canons/ops/semantic-classes.yaml",
            ]);
            assert_eq!(
                nested,
                vec![
                    PathBuf::from(".canons/security/semantic-classes.yaml"),
                    PathBuf::from("packages/api/.canons/ops/semantic-classes.yaml"),
                ]
            );
        }
    }

    mod visibility_and_isolation {
        use super::*;

        #[test]
        fn downward_visibility_sibling_isolation_and_realm_parity() {
            let reg = sample_monorepo_registry();
            assert_eq!(
                reg.semantic_class_files(),
                &[
                    PathBuf::from(".canons/semantic-classes.yaml"),
                    PathBuf::from("packages/api/.canons/semantic-classes.yaml"),
                    PathBuf::from("packages/web/.canons/semantic-classes.yaml"),
                ]
            );

            let root = reg.catalog_for_scope(None);
            assert!(root.contains("doc:postmortem"));
            assert!(!root.contains("doc:runbook"));
            assert_eq!(root.suggest_slug("pm"), Some("doc:postmortem"));
            assert_eq!(root.suggest_slug("rfc-doc"), Some("doc:rfc"));

            let api = reg.catalog_for_exhibit("packages/api/docs/oncall.md");
            assert!(api.contains("doc:postmortem"));
            assert_eq!(
                api.get("doc:runbook").expect("api runbook").description,
                "Backend API operational runbook with on-call procedures and alerting steps."
            );
            assert_eq!(api.suggest_slug("ops"), Some("doc:runbook"));

            let web = reg.catalog_for_exhibit("packages/web/docs/release.md");
            assert!(web.contains("doc:postmortem"));
            assert_eq!(
                web.get("doc:runbook").expect("web runbook").description,
                "Frontend web release and CDN cache-invalidation runbook."
            );

            let std_canon = parse_canon(
                "---\n---\nStandard rule MUST hold.\n",
                &ParseCanonOptions::with_source_ref("standard:docs/check"),
            )
            .expect("std canon");
            assert!(!reg.catalog_for_canon(&std_canon).contains("doc:postmortem"));

            let inline_canon = parse_canon(
                "---\n---\nInline rule MUST hold.\n",
                &ParseCanonOptions::with_source_ref("inline:check"),
            )
            .expect("inline canon");
            assert!(
                reg.catalog_for_canon(&inline_canon)
                    .contains("doc:postmortem")
            );

            assert_eq!(
                reg.defining_files_for_slug("doc:runbook"),
                Some(
                    &[
                        PathBuf::from("packages/api/.canons/semantic-classes.yaml"),
                        PathBuf::from("packages/web/.canons/semantic-classes.yaml"),
                    ][..]
                )
            );
        }
    }

    mod validation_errors {
        use super::*;

        #[test]
        fn accepts_empty_comment_only_and_alias_only_files() {
            let empty = BTreeMap::from([(".canons/semantic-classes.yaml", "# comment only\n")]);
            assert!(WorkspaceSemanticClassRegistry::compile(&empty).is_ok());

            let alias_only = BTreeMap::from([(
                ".canons/semantic-classes.yaml",
                "aliases:\n  design-doc: doc:rfc\n",
            )]);
            let reg = WorkspaceSemanticClassRegistry::compile(&alias_only).expect("alias-only");
            assert_eq!(
                reg.catalog_for_scope(None).suggest_slug("design-doc"),
                Some("doc:rfc")
            );
        }

        #[test]
        fn rejects_shadowing_and_alias_collisions() {
            let cases = [
                (
                    "shadow builtin slug",
                    BTreeMap::from([(
                        ".canons/semantic-classes.yaml",
                        "semantic-classes:\n  doc:adr: \"override\"\n",
                    )]),
                ),
                (
                    "shadow builtin alias via slug",
                    BTreeMap::from([(
                        ".canons/semantic-classes.yaml",
                        "semantic-classes:\n  readership:ai: \"override\"\n",
                    )]),
                ),
                (
                    "shadow builtin alias via alias",
                    BTreeMap::from([(
                        ".canons/semantic-classes.yaml",
                        "aliases:\n  adr: doc:rfc\n",
                    )]),
                ),
                (
                    "shadow ancestor slug",
                    BTreeMap::from([
                        (
                            ".canons/semantic-classes.yaml",
                            "semantic-classes:\n  doc:runbook: \"root\"\n",
                        ),
                        (
                            "packages/api/.canons/semantic-classes.yaml",
                            "semantic-classes:\n  doc:runbook: \"child\"\n",
                        ),
                    ]),
                ),
                (
                    "shadow ancestor alias",
                    BTreeMap::from([
                        (
                            ".canons/semantic-classes.yaml",
                            "aliases:\n  my-rfc: doc:rfc\n",
                        ),
                        (
                            "packages/api/.canons/semantic-classes.yaml",
                            "aliases:\n  my-rfc: doc:adr\n",
                        ),
                    ]),
                ),
                (
                    "local alias collides with local slug",
                    BTreeMap::from([(
                        ".canons/semantic-classes.yaml",
                        "semantic-classes:\n  doc:runbook: \"runbook\"\naliases:\n  doc:runbook: doc:runbook\n",
                    )]),
                ),
            ];

            for (label, files) in cases {
                assert!(
                    WorkspaceSemanticClassRegistry::compile(&files).is_err(),
                    "expected error for case: {label}"
                );
            }
        }

        #[test]
        fn rejects_invalid_schemas() {
            let cases = [
                (
                    "invalid slug syntax",
                    BTreeMap::from([(
                        ".canons/semantic-classes.yaml",
                        "semantic-classes:\n  NotValid: \"desc\"\n",
                    )]),
                ),
                (
                    "invalid alias syntax",
                    BTreeMap::from([(
                        ".canons/semantic-classes.yaml",
                        "aliases:\n  Bad Alias: doc:rfc\n",
                    )]),
                ),
                (
                    "empty description",
                    BTreeMap::from([(
                        ".canons/semantic-classes.yaml",
                        "semantic-classes:\n  doc:runbook: \"   \"\n",
                    )]),
                ),
                (
                    "unknown alias target",
                    BTreeMap::from([(
                        ".canons/semantic-classes.yaml",
                        "aliases:\n  rb: doc:nonexistent\n",
                    )]),
                ),
                (
                    "unrecognized top-level key",
                    BTreeMap::from([(".canons/semantic-classes.yaml", "extra-key: true\n")]),
                ),
                (
                    "malformed yaml",
                    BTreeMap::from([(
                        ".canons/semantic-classes.yaml",
                        "semantic-classes: [unclosed",
                    )]),
                ),
            ];

            for (label, files) in cases {
                assert!(
                    WorkspaceSemanticClassRegistry::compile(&files).is_err(),
                    "expected error for case: {label}"
                );
            }
        }
    }
}
