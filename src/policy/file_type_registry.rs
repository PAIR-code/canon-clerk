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

//! Scoped workspace `<scope>/.canons/file-types.yaml` discovery, downward visibility merging,
//! and per-scope [`FileTypeCatalog`] resolution (`SPEC.md` §7.5, `docs/architecture/policy.md` §6).

use super::file_type_catalog::{FileTypeCatalog, FileTypeLayer};
use super::{PolicyError, PolicyFilePathKind};
use crate::canon::{Canon, CanonSourceKind};
use crate::discover::glob_matcher::normalize_workspace_path;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Canonical filename for declarative scoped file-type catalog files (`SPEC.md` §7.5).
pub const FILE_TYPES_FILENAME: &str = "file-types.yaml";

/// Classifies a workspace-relative POSIX path as a direct `<scope>/.canons/file-types.yaml`,
/// an ignored nested `file-types.yaml` inside a `.canons/` subdirectory, or an unrelated file
/// (`SPEC.md` §7.5).
pub fn classify_file_types_file_path(rel_path: impl AsRef<Path>) -> PolicyFilePathKind {
    let raw = rel_path.as_ref().to_string_lossy();
    let Ok(normalized) = normalize_workspace_path(&raw) else {
        return PolicyFilePathKind::Other;
    };
    let segments: Vec<&str> = normalized.split('/').filter(|s| !s.is_empty()).collect();
    if segments.last().copied() != Some(FILE_TYPES_FILENAME) {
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

/// Returns `true` when `rel_path` is a canonical direct-child `<scope>/.canons/file-types.yaml`
/// path, and `false` otherwise.
pub fn is_direct_file_types_file_path(rel_path: impl AsRef<Path>) -> bool {
    matches!(
        classify_file_types_file_path(rel_path),
        PolicyFilePathKind::Direct { .. }
    )
}

/// Returns all ignored nested `file-types.yaml` paths inside `.canons/` subdirectories in
/// ascending lexicographical order.
pub fn detect_nested_file_types_files<I, P>(existing_files: I) -> Vec<PathBuf>
where
    I: IntoIterator<Item = P>,
    P: AsRef<Path>,
{
    let mut nested: Vec<PathBuf> = existing_files
        .into_iter()
        .filter(|path| {
            matches!(
                classify_file_types_file_path(path.as_ref()),
                PolicyFilePathKind::Nested
            )
        })
        .map(|path| path.as_ref().to_path_buf())
        .collect();
    nested.sort();
    nested
}

/// Compiled workspace registry of scoped `<scope>/.canons/file-types.yaml` catalogs merged downward
/// on top of the immutable built-in [`FileTypeCatalog`] (`SPEC.md` §7.5).
#[derive(Debug, Clone, Default)]
pub struct WorkspaceFileTypeRegistry {
    file_type_files: Vec<PathBuf>,
    scope_catalogs: BTreeMap<Option<String>, FileTypeCatalog>,
}

impl WorkspaceFileTypeRegistry {
    /// Compiles and validates all direct `<scope>/.canons/file-types.yaml` files in `raw_files`
    /// top-down (root first, then by scope depth), enforcing non-shadowing, defining-scope
    /// containment, cross-scope reference validity, and DAG acyclicity.
    ///
    /// # Errors
    ///
    /// Returns [`PolicyError::InvalidPolicyFile`] (mapped to CLI exit code `2`) if any discovered
    /// `file-types.yaml` violates schema, containment, non-shadowing, reference, or cycle rules.
    pub fn compile<K, V>(raw_files: &BTreeMap<K, V>) -> Result<Self, PolicyError>
    where
        K: AsRef<Path>,
        V: AsRef<str>,
    {
        let mut entries: Vec<(Option<String>, &Path, &str)> = Vec::new();
        let mut file_type_files = Vec::new();

        for (path, raw_yaml) in raw_files {
            let path_ref = path.as_ref();
            if let PolicyFilePathKind::Direct { scope } = classify_file_types_file_path(path_ref) {
                file_type_files.push(path_ref.to_path_buf());
                entries.push((scope, path_ref, raw_yaml.as_ref()));
            }
        }
        file_type_files.sort();

        entries.sort_by(|(scope_a, path_a, _), (scope_b, path_b, _)| {
            scope_depth(scope_a.as_deref())
                .cmp(&scope_depth(scope_b.as_deref()))
                .then_with(|| scope_a.cmp(scope_b))
                .then_with(|| path_a.cmp(path_b))
        });

        let mut scope_catalogs: BTreeMap<Option<String>, FileTypeCatalog> = BTreeMap::new();
        for (scope, path, raw_yaml) in entries {
            let parent_catalog = find_ancestor_catalog(&scope_catalogs, scope.as_deref());
            let merged = parent_catalog
                .extend(FileTypeLayer {
                    defining_scope: scope.as_deref().map(Path::new),
                    origin_path: path,
                    raw_yaml,
                })
                .map_err(|err| PolicyError::InvalidPolicyFile {
                    path: path.to_string_lossy().into_owned(),
                    message: err.to_string(),
                })?;
            scope_catalogs.insert(scope, merged);
        }

        Ok(Self {
            file_type_files,
            scope_catalogs,
        })
    }

    /// Returns workspace-relative paths of all compiled direct `<scope>/.canons/file-types.yaml`
    /// files in ascending lexicographical order.
    pub fn file_type_files(&self) -> &[PathBuf] {
        &self.file_type_files
    }

    /// Resolves the [`FileTypeCatalog`] visible to canons at `scope`, walking
    /// `[scope -> parent -> ... -> root]` and falling back to [`FileTypeCatalog::embedded`].
    ///
    /// When `scope` is `None` (or empty), resolves directly at the repository root
    /// (`.canons/file-types.yaml` if present, otherwise [`FileTypeCatalog::embedded`]).
    pub fn catalog_for_scope(&self, scope: Option<&Path>) -> &FileTypeCatalog {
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
        self.scope_catalogs
            .get(&None)
            .unwrap_or_else(|| FileTypeCatalog::embedded())
    }

    /// Resolves the [`FileTypeCatalog`] visible to `canon` (`SPEC.md` §7.5):
    /// - Embedded `standard:*` and `extended:*` canons always evaluate against [`FileTypeCatalog::embedded`].
    /// - Workspace canons and root-scoped `inline:*` canons evaluate against their scope's catalog.
    pub fn catalog_for_canon(&self, canon: &Canon) -> &FileTypeCatalog {
        if matches!(
            canon.source_kind,
            Some(CanonSourceKind::Standard | CanonSourceKind::Extended)
        ) {
            return FileTypeCatalog::embedded();
        }
        self.catalog_for_scope(canon.scope.as_deref().map(Path::new))
    }
}

fn scope_depth(scope: Option<&str>) -> usize {
    match scope {
        None | Some("") => 0,
        Some(s) => s.split('/').count(),
    }
}

fn find_ancestor_catalog<'a>(
    compiled: &'a BTreeMap<Option<String>, FileTypeCatalog>,
    scope: Option<&str>,
) -> &'a FileTypeCatalog {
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
    FileTypeCatalog::embedded()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canon::{ParseCanonOptions, parse_canon};

    fn sample_monorepo_registry() -> WorkspaceFileTypeRegistry {
        let mut raw = BTreeMap::new();
        raw.insert(
            ".canons/file-types.yaml".to_string(),
            r#"
file-types:
  repo-idl:
    - allow: "**/*.proto"
  pkg-gen:
    - allow: "packages/*/gen/**"
aliases:
  idl: repo-idl
"#
            .to_string(),
        );
        raw.insert(
            "packages/api/.canons/file-types.yaml".to_string(),
            r#"
file-types:
  api-gen:
    - allow: "gen/**"
  api-code:
    - allow: all
      file-type: [rust, repo-idl]
  shared-name:
    - allow: "**/*.api"
aliases:
  agen: api-gen
"#
            .to_string(),
        );
        raw.insert(
            "packages/web/.canons/file-types.yaml".to_string(),
            r#"
file-types:
  shared-name:
    - allow: "**/*.web"
aliases:
  agen: shared-name
"#
            .to_string(),
        );
        WorkspaceFileTypeRegistry::compile(&raw).expect("valid registry")
    }

    mod path_classification {
        use super::*;

        #[test]
        fn test_classify_and_detect_nested_file_types_paths() {
            assert_eq!(
                classify_file_types_file_path(".canons/file-types.yaml"),
                PolicyFilePathKind::Direct { scope: None }
            );
            assert_eq!(
                classify_file_types_file_path("packages/api/.canons/file-types.yaml"),
                PolicyFilePathKind::Direct {
                    scope: Some("packages/api".to_string())
                }
            );
            assert_eq!(
                classify_file_types_file_path(".canons/security/file-types.yaml"),
                PolicyFilePathKind::Nested
            );
            assert_eq!(
                classify_file_types_file_path("packages/api/.canons/sub/file-types.yaml"),
                PolicyFilePathKind::Nested
            );
            assert_eq!(
                classify_file_types_file_path(".canons/file-types.yml"),
                PolicyFilePathKind::Other
            );
            assert_eq!(
                classify_file_types_file_path("file-types.yaml"),
                PolicyFilePathKind::Other
            );

            let existing = [
                ".canons/file-types.yaml",
                ".canons/security/file-types.yaml",
                "packages/api/.canons/sub/file-types.yaml",
            ];
            assert_eq!(
                detect_nested_file_types_files(existing),
                vec![
                    PathBuf::from(".canons/security/file-types.yaml"),
                    PathBuf::from("packages/api/.canons/sub/file-types.yaml"),
                ]
            );
        }
    }

    mod scope_visibility_and_routing {
        use super::*;

        #[test]
        fn test_downward_visibility_sibling_isolation_and_subsumption() {
            let registry = sample_monorepo_registry();
            assert_eq!(
                registry.file_type_files(),
                &[
                    PathBuf::from(".canons/file-types.yaml"),
                    PathBuf::from("packages/api/.canons/file-types.yaml"),
                    PathBuf::from("packages/web/.canons/file-types.yaml"),
                ]
            );

            let root_cat = registry.catalog_for_scope(None);
            let api_cat = registry.catalog_for_scope(Some(Path::new("packages/api")));
            let api_v2_cat = registry.catalog_for_scope(Some(Path::new("packages/api/v2")));
            let web_cat = registry.catalog_for_scope(Some(Path::new("packages/web")));

            assert!(root_cat.contains("repo-idl"));
            assert!(!root_cat.contains("api-gen"));
            assert!(api_cat.contains("repo-idl") && api_cat.contains("api-gen"));
            assert!(api_v2_cat.contains("repo-idl") && api_v2_cat.contains("api-gen"));
            assert!(!web_cat.contains("api-gen") && web_cat.contains("shared-name"));

            assert_eq!(api_cat.suggest_slug("agen"), Some("api-gen"));
            assert_eq!(web_cat.suggest_slug("agen"), Some("shared-name"));
            assert_eq!(root_cat.suggest_slug("agen"), None);
            assert_eq!(api_v2_cat.suggest_slug("idl"), Some("repo-idl"));

            assert!(api_cat.subsumes("api-code", "rust"));
            assert!(api_cat.subsumes("api-code", "repo-idl"));
            assert!(api_v2_cat.subsumes("api-code", "repo-idl"));
        }

        #[test]
        fn test_defining_scope_anchoring_and_canon_catalog_routing() {
            let registry = sample_monorepo_registry();
            let api_cat = registry.catalog_for_scope(Some(Path::new("packages/api")));
            let web_cat = registry.catalog_for_scope(Some(Path::new("packages/web")));

            let api_gen_tag = vec!["api-gen".to_string()];
            assert!(api_cat.matches_tags("packages/api/gen/v1.pb.go", &api_gen_tag, &mut || None));
            assert!(!api_cat.matches_tags(
                "packages/api/sub/gen/v1.pb.go",
                &api_gen_tag,
                &mut || None
            ));
            assert!(!api_cat.matches_tags("gen/v1.pb.go", &api_gen_tag, &mut || None));

            let pkg_gen_tag = vec!["pkg-gen".to_string()];
            assert!(api_cat.matches_tags("packages/api/gen/v1.pb.go", &pkg_gen_tag, &mut || None));

            let shared = vec!["shared-name".to_string()];
            assert!(api_cat.matches_tags("packages/api/foo.api", &shared, &mut || None));
            assert!(!api_cat.matches_tags("packages/api/foo.web", &shared, &mut || None));
            assert!(web_cat.matches_tags("packages/web/foo.web", &shared, &mut || None));
            assert!(!web_cat.matches_tags("packages/web/foo.api", &shared, &mut || None));

            let standard_canon = parse_canon(
                "---\n---\nRule MUST hold.",
                &ParseCanonOptions::with_source_ref("standard:test/rule"),
            )
            .expect("standard canon");
            assert!(
                !registry
                    .catalog_for_canon(&standard_canon)
                    .contains("repo-idl")
            );

            let inline_canon = parse_canon(
                "---\n---\nRule MUST hold.",
                &ParseCanonOptions::with_source_ref("inline:ad-hoc"),
            )
            .expect("inline canon");
            assert!(
                registry
                    .catalog_for_canon(&inline_canon)
                    .contains("repo-idl")
            );
        }
    }

    mod compile_validation {
        use super::*;

        #[test]
        fn test_non_shadowing_traversal_cycles_and_empty_noop() {
            let empty = BTreeMap::from([(
                ".canons/file-types.yaml".to_string(),
                "# comment\n".to_string(),
            )]);
            let reg =
                WorkspaceFileTypeRegistry::compile(&empty).expect("empty file-types.yaml is no-op");
            assert_eq!(
                reg.file_type_files(),
                &[PathBuf::from(".canons/file-types.yaml")]
            );
            assert!(reg.catalog_for_scope(None).contains("rust"));

            let shadow_builtin_slug = BTreeMap::from([(
                ".canons/file-types.yaml".to_string(),
                "file-types:\n  rust:\n    - allow: '**/*.rs'\n".to_string(),
            )]);
            let err = WorkspaceFileTypeRegistry::compile(&shadow_builtin_slug)
                .expect_err("must reject shadowing built-in slug");
            assert!(err.to_string().contains("cannot shadow"));

            let shadow_builtin_alias = BTreeMap::from([(
                ".canons/file-types.yaml".to_string(),
                "file-types:\n  py:\n    - allow: '**/*.py'\n".to_string(),
            )]);
            assert!(
                WorkspaceFileTypeRegistry::compile(&shadow_builtin_alias)
                    .expect_err("must reject slug shadowing built-in alias")
                    .to_string()
                    .contains("cannot shadow")
            );

            let shadow_builtin_alias_via_alias = BTreeMap::from([(
                ".canons/file-types.yaml".to_string(),
                "file-types:\n  custom-py:\n    - allow: '**/*.cpy'\naliases:\n  py: custom-py\n"
                    .to_string(),
            )]);
            assert!(
                WorkspaceFileTypeRegistry::compile(&shadow_builtin_alias_via_alias)
                    .expect_err("must reject alias shadowing built-in alias")
                    .to_string()
                    .contains("cannot shadow")
            );

            let shadow_ancestor_slug = BTreeMap::from([
                (
                    ".canons/file-types.yaml".to_string(),
                    "file-types:\n  company-idl:\n    - allow: '**/*.idl'\naliases:\n  cidl: company-idl\n"
                        .to_string(),
                ),
                (
                    "packages/api/.canons/file-types.yaml".to_string(),
                    "file-types:\n  company-idl:\n    - allow: '**/*.proto'\n".to_string(),
                ),
            ]);
            let err = WorkspaceFileTypeRegistry::compile(&shadow_ancestor_slug)
                .expect_err("must reject shadowing ancestor slug");
            assert!(err.to_string().contains(".canons/file-types.yaml"));

            let shadow_ancestor_alias = BTreeMap::from([
                (
                    ".canons/file-types.yaml".to_string(),
                    "file-types:\n  company-idl:\n    - allow: '**/*.idl'\naliases:\n  cidl: company-idl\n"
                        .to_string(),
                ),
                (
                    "packages/api/.canons/file-types.yaml".to_string(),
                    "file-types:\n  api-idl:\n    - allow: '**/*.proto'\naliases:\n  cidl: api-idl\n"
                        .to_string(),
                ),
            ]);
            assert!(
                WorkspaceFileTypeRegistry::compile(&shadow_ancestor_alias)
                    .expect_err("must reject shadowing ancestor alias")
                    .to_string()
                    .contains("cannot shadow")
            );

            let traversal = BTreeMap::from([(
                "packages/api/.canons/file-types.yaml".to_string(),
                "file-types:\n  bad:\n    - allow: '../other/**'\n".to_string(),
            )]);
            assert!(WorkspaceFileTypeRegistry::compile(&traversal).is_err());

            let leading_slash = BTreeMap::from([(
                ".canons/file-types.yaml".to_string(),
                "file-types:\n  bad:\n    - allow: '/etc/**'\n".to_string(),
            )]);
            assert!(WorkspaceFileTypeRegistry::compile(&leading_slash).is_err());

            let cycle = BTreeMap::from([(
                ".canons/file-types.yaml".to_string(),
                "file-types:\n  a:\n    - allow: all\n      file-type: b\n  b:\n    - allow: all\n      file-type: a\n"
                    .to_string(),
            )]);
            assert!(
                WorkspaceFileTypeRegistry::compile(&cycle)
                    .expect_err("must reject cycle")
                    .to_string()
                    .contains("cyclic")
            );
        }
    }
}
