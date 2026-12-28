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

//! Branch D (`census`): Deterministic repository inventory stage
//! (`docs/architecture/nodes/census.md`).

mod classify;
mod walk;

use crate::caseload::{Caseload, CaseloadCensus, DEFAULT_CENSUS_MAX_FILES};
use crate::policy::{PolicyError, WorkspaceFileTypeRegistry};
use std::fmt;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

/// Environment variable overriding the default entry-count safety cap for `census`.
pub const ENV_CENSUS_MAX_FILES: &str = "CANON_CLERK_CENSUS_MAX_FILES";

/// Environment variable setting an optional maximum traversal depth for `census`.
pub const ENV_CENSUS_MAX_DEPTH: &str = "CANON_CLERK_CENSUS_MAX_DEPTH";

/// Single-sourced default entry-count safety cap as a non-zero domain integer (`100_000`).
#[allow(
    clippy::expect_used,
    reason = "DEFAULT_CENSUS_MAX_FILES is a non-zero compile-time constant"
)]
pub const DEFAULT_CENSUS_MAX_FILES_NONZERO: NonZeroUsize =
    NonZeroUsize::new(DEFAULT_CENSUS_MAX_FILES).expect("default max_files is non-zero");

/// Narrow typed configuration options controlling `census` execution
/// (`docs/architecture/nodes/census.md` §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CensusOptions {
    /// Deterministic cap on inventoried file entries (`>= 1`).
    pub max_files: NonZeroUsize,
    /// Optional maximum directory traversal depth (`>= 1`), or `None` when unbounded.
    pub max_depth: Option<NonZeroUsize>,
}

impl Default for CensusOptions {
    fn default() -> Self {
        Self {
            max_files: DEFAULT_CENSUS_MAX_FILES_NONZERO,
            max_depth: None,
        }
    }
}

/// Domain error returned by [`execute_census_on_disk`] and census bound resolvers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CensusError {
    /// Target root directory does not exist or cannot be opened/read.
    MissingOrUnreadableRoot {
        /// Target path supplied by the caller.
        path: PathBuf,
        /// Underlying OS error description.
        message: String,
    },
    /// Target root path exists but is not a directory.
    NotADirectory {
        /// Target path supplied by the caller.
        path: PathBuf,
    },
    /// A `--census-max-files` / `--census-max-depth` flag or env var was zero or unparseable.
    InvalidBound {
        /// CLI flag or environment variable name.
        name: &'static str,
        /// Invalid supplied value.
        value: String,
    },
    /// Workspace `<scope>/.canons/file-types.yaml` validation error.
    Policy(PolicyError),
}

impl fmt::Display for CensusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingOrUnreadableRoot { path, message } => write!(
                f,
                "Cannot read census target directory `{}` ({message}). Verify the path exists and you have read/execute permissions, or pass an explicit directory path.",
                path.display()
            ),
            Self::NotADirectory { path } => write!(
                f,
                "Census target `{}` is not a directory. Pass a directory path (or omit the path to inventory the current directory).",
                path.display()
            ),
            Self::InvalidBound { name, value } => write!(
                f,
                "Invalid `{name}` value `{value}`: expected a positive integer >= 1."
            ),
            Self::Policy(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for CensusError {}

/// Resolves the effective `max_files` cap following `CLI flag > env var > single-sourced core default`.
///
/// - When `cli_override` is `None`, falls back to `env_raw`.
/// - When `env_raw` is `None` or blank/whitespace-only, falls back to [`DEFAULT_CENSUS_MAX_FILES_NONZERO`].
///
/// # Errors
///
/// Returns [`CensusError::InvalidBound`] if `cli_override` is `None` and `env_raw` is non-empty
/// and cannot be parsed as a positive integer `>= 1`.
pub fn resolve_census_max_files(
    cli_override: Option<NonZeroUsize>,
    env_raw: Option<&str>,
) -> Result<NonZeroUsize, CensusError> {
    if let Some(value) = cli_override {
        return Ok(value);
    }
    if let Some(raw) = env_raw.map(str::trim).filter(|s| !s.is_empty()) {
        return parse_positive_bound(ENV_CENSUS_MAX_FILES, raw);
    }
    Ok(DEFAULT_CENSUS_MAX_FILES_NONZERO)
}

/// Resolves the optional `max_depth` cap following `CLI flag > env var > unbounded`.
///
/// - When `cli_override` is `None`, falls back to `env_raw`.
/// - Returns `Ok(None)` when both `cli_override` and `env_raw` are omitted (or `env_raw` is blank),
///   indicating unbounded traversal depth.
///
/// # Errors
///
/// Returns [`CensusError::InvalidBound`] if `cli_override` is `None` and `env_raw` is non-empty
/// and cannot be parsed as a positive integer `>= 1`.
pub fn resolve_census_max_depth(
    cli_override: Option<NonZeroUsize>,
    env_raw: Option<&str>,
) -> Result<Option<NonZeroUsize>, CensusError> {
    if let Some(value) = cli_override {
        return Ok(Some(value));
    }
    if let Some(raw) = env_raw.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(Some(parse_positive_bound(ENV_CENSUS_MAX_DEPTH, raw)?));
    }
    Ok(None)
}

fn parse_positive_bound(name: &'static str, raw: &str) -> Result<NonZeroUsize, CensusError> {
    let parsed = raw
        .parse::<usize>()
        .ok()
        .and_then(NonZeroUsize::new)
        .ok_or_else(|| CensusError::InvalidBound {
            name,
            value: raw.to_string(),
        })?;
    Ok(parsed)
}

/// Executes Branch D (`census`) against `root_dir`, enriching `.census` on `caseload` without
/// mutating any pre-existing namespaces.
///
/// # Errors
///
/// Returns [`CensusError::MissingOrUnreadableRoot`] or [`CensusError::NotADirectory`] when
/// `root_dir` cannot be traversed, or [`CensusError::Policy`] when a discovered
/// `<scope>/.canons/file-types.yaml` catalog is malformed.
pub fn execute_census_on_disk(
    caseload: &Caseload,
    root_dir: &Path,
    options: &CensusOptions,
) -> Result<Caseload, CensusError> {
    let mut walk_output = walk::walk_target_tree(root_dir, options)?;
    let registry = WorkspaceFileTypeRegistry::compile(&walk_output.raw_file_types)
        .map_err(CensusError::Policy)?;
    let file_type_files: Vec<String> = registry
        .file_type_files()
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();

    let inventory = classify::classify_and_rollup(
        walk_output.files,
        &registry,
        &mut walk_output.inaccessible_entries,
    );

    let census = CaseloadCensus {
        file_type_files,
        fallback_prune_applied: walk_output.fallback_prune_applied,
        max_files_limit: options.max_files.get(),
        max_depth_limit: options.max_depth.map(NonZeroUsize::get),
        truncated: walk_output.truncated,
        total_files: inventory.entries.len(),
        total_bytes: inventory.total_bytes,
        text_files: inventory.text_files,
        text_bytes: inventory.text_bytes,
        estimated_text_tokens: inventory.estimated_text_tokens,
        binary_files: inventory.binary_files,
        binary_bytes: inventory.binary_bytes,
        entries: inventory.entries,
        directory_rollups: inventory.directory_rollups,
        inaccessible_entries: walk_output.inaccessible_entries,
    };

    Ok(caseload.clone().with_census(census))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caseload::{CensusEntryKind, CensusInaccessibleReason, DEFAULT_CENSUS_MAX_FILES};
    use crate::policy::ContentClass;
    use std::fs;
    use std::path::Path;
    use tempfile::TempDir;

    fn write_file(root: &Path, rel: &str, bytes: &[u8]) {
        let full = root.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(&full, bytes).expect("write fixture file");
    }

    mod traversal_and_ignore {
        use super::*;

        #[test]
        fn honors_nested_gitignore_negation_git_exclude_and_preserves_dotfiles() {
            let temp = TempDir::new().expect("tempdir");
            let root = temp.path();

            write_file(root, ".gitignore", b"*.log\nignored_dir/\n!keep.log\n");
            write_file(root, ".git/HEAD", b"ref: refs/heads/main\n");
            write_file(root, ".git/info/exclude", b"local-secret.txt\n");
            write_file(root, ".github/workflows/ci.yml", b"name: ci\n");
            write_file(root, ".eslintrc", b"{}\n");
            write_file(root, "drop.log", b"ignored\n");
            write_file(root, "keep.log", b"kept\n");
            write_file(root, "local-secret.txt", b"excluded\n");
            write_file(root, "ignored_dir/a.rs", b"fn a() {}\n");
            write_file(root, "sub/.gitignore", b"*.tmp\n!important.tmp\n");
            write_file(root, "sub/a.tmp", b"ignored\n");
            write_file(root, "sub/important.tmp", b"kept\n");
            write_file(root, "sub/main.rs", b"fn main() {}\n");

            let out = execute_census_on_disk(&Caseload::new(), root, &CensusOptions::default())
                .expect("census succeeds");
            let census = out.census.expect("census populated");
            assert!(!census.fallback_prune_applied);
            assert!(!census.truncated);

            let paths: Vec<&str> = census.entries.iter().map(|e| e.path.as_str()).collect();
            assert_eq!(
                paths,
                vec![
                    ".eslintrc",
                    ".github/workflows/ci.yml",
                    ".gitignore",
                    "keep.log",
                    "sub/.gitignore",
                    "sub/important.tmp",
                    "sub/main.rs",
                ]
            );
        }

        #[test]
        fn isolates_from_parent_directory_gitignore() {
            let outer = TempDir::new().expect("outer tempdir");
            write_file(outer.path(), ".gitignore", b"*.rs\n");
            let target = outer.path().join("repo");
            fs::create_dir_all(&target).expect("create target dir");
            write_file(&target, "lib.rs", b"pub fn hi() {}\n");

            let out = execute_census_on_disk(&Caseload::new(), &target, &CensusOptions::default())
                .expect("census succeeds");
            let census = out.census.expect("census populated");
            let paths: Vec<&str> = census.entries.iter().map(|e| e.path.as_str()).collect();
            assert_eq!(paths, vec!["lib.rs"]);
        }

        #[test]
        fn root_absent_fallback_prune_anchors_build_dirs_and_prunes_vendor_dirs() {
            let temp = TempDir::new().expect("tempdir");
            let root = temp.path();

            write_file(root, "target/debug/app", b"binary");
            write_file(root, "dist/bundle.js", b"console.log(1)");
            write_file(root, "build/out.o", b"obj");
            write_file(root, "node_modules/pkg/index.js", b"module.exports = 1");
            write_file(root, "packages/web/node_modules/x/a.js", b"1");
            write_file(root, "py/.venv/lib.py", b"x = 1");
            write_file(root, "py/__pycache__/a.pyc", b"pyc");
            write_file(root, "src/target/mod.rs", b"pub fn target_mod() {}\n");
            write_file(root, "pkg/build/gen.rs", b"pub fn gen() {}\n");
            write_file(root, "README.md", b"# Hello\n");

            let out = execute_census_on_disk(&Caseload::new(), root, &CensusOptions::default())
                .expect("census succeeds");
            let census = out.census.expect("census populated");
            assert!(census.fallback_prune_applied);

            let paths: Vec<&str> = census.entries.iter().map(|e| e.path.as_str()).collect();
            assert_eq!(
                paths,
                vec!["README.md", "pkg/build/gen.rs", "src/target/mod.rs"]
            );
        }
    }

    mod classification_and_peeking {
        use super::*;

        #[test]
        fn classifies_known_text_binary_and_scoped_file_types_with_rollups() {
            let temp = TempDir::new().expect("tempdir");
            let root = temp.path();

            write_file(
                root,
                ".canons/file-types.yaml",
                b"file-types:\n  wgsl-shader:\n    - allow: \"**/*.wgsl\"\n  model-weights:\n    - allow: \"**/*.weights\"\n",
            );
            write_file(root, "src/lib.rs", b"pub fn alpha() {}\n");
            write_file(root, "shaders/tri.wgsl", b"@vertex fn main() {}\n");
            write_file(root, "assets/logo.png", b"\x89PNG\r\n\x1a\n\x00\x00");
            write_file(root, "assets/net.weights", b"\x00\x01\x02\x03binary");

            let out = execute_census_on_disk(&Caseload::new(), root, &CensusOptions::default())
                .expect("census succeeds");
            let census = out.census.expect("census populated");
            assert_eq!(census.file_type_files, vec![".canons/file-types.yaml"]);

            let by_path = |p: &str| {
                census
                    .entries
                    .iter()
                    .find(|e| e.path == p)
                    .expect("entry present")
            };

            let rust_entry = by_path("src/lib.rs");
            assert_eq!(rust_entry.content_class, ContentClass::Text);
            assert_eq!(rust_entry.estimated_tokens, Some(rust_entry.bytes / 4));
            assert!(rust_entry.file_types.contains(&"rust".to_string()));
            assert_eq!(rust_entry.shebang, None);

            let shader = by_path("shaders/tri.wgsl");
            assert_eq!(shader.content_class, ContentClass::Text);
            assert_eq!(shader.estimated_tokens, Some(shader.bytes / 4));
            assert_eq!(shader.file_types, vec!["wgsl-shader"]);

            let logo = by_path("assets/logo.png");
            assert_eq!(logo.content_class, ContentClass::Binary);
            assert_eq!(logo.estimated_tokens, None);
            assert_eq!(logo.file_types, vec!["image"]);

            let weights = by_path("assets/net.weights");
            assert_eq!(weights.content_class, ContentClass::Binary);
            assert_eq!(weights.estimated_tokens, None);
            assert_eq!(weights.file_types, vec!["model-weights"]);

            let rollup_dirs: Vec<&str> = census
                .directory_rollups
                .iter()
                .map(|r| r.directory.as_str())
                .collect();
            assert_eq!(rollup_dirs, vec![".canons", "assets", "shaders", "src"]);
        }

        #[test]
        fn partitions_totals_rollups_and_serializes_binary_tokens_as_null() {
            let temp = TempDir::new().expect("tempdir");
            let root = temp.path();

            write_file(root, "src/lib.rs", b"pub fn alpha() {}\n");
            write_file(root, "assets/logo.png", b"\x89PNG\r\n\x1a\n\x00\x00");

            let out = execute_census_on_disk(&Caseload::new(), root, &CensusOptions::default())
                .expect("census succeeds");
            let census = out.census.expect("census populated");

            let rust_entry = census
                .entries
                .iter()
                .find(|e| e.path == "src/lib.rs")
                .expect("rust entry");
            let logo = census
                .entries
                .iter()
                .find(|e| e.path == "assets/logo.png")
                .expect("logo entry");

            assert_eq!(
                (
                    census.total_files,
                    census.text_files,
                    census.binary_files,
                    census.text_bytes,
                    census.binary_bytes,
                    census.estimated_text_tokens,
                ),
                (2, 1, 1, rust_entry.bytes, logo.bytes, rust_entry.bytes / 4,)
            );

            let serialized_logo = serde_json::to_string(logo).expect("serialize binary entry");
            assert!(
                serialized_logo.contains("\"estimated_tokens\":null"),
                "binary entry must serialize estimated_tokens as explicit null: {serialized_logo}"
            );

            let assets_rollup = census
                .directory_rollups
                .iter()
                .find(|r| r.directory == "assets")
                .expect("assets rollup");
            assert_eq!(
                (
                    assets_rollup.text_files,
                    assets_rollup.estimated_text_tokens,
                    assets_rollup.text_file_type_counts.is_empty(),
                    assets_rollup.binary_files,
                    assets_rollup.binary_bytes,
                    assets_rollup.binary_file_type_counts.get("image"),
                ),
                (0, 0, true, 1, logo.bytes, Some(&1))
            );

            let src_rollup = census
                .directory_rollups
                .iter()
                .find(|r| r.directory == "src")
                .expect("src rollup");
            assert_eq!(
                (
                    src_rollup.text_files,
                    src_rollup.binary_files,
                    src_rollup.estimated_text_tokens,
                    src_rollup.text_file_type_counts.get("rust"),
                    src_rollup.binary_file_type_counts.is_empty(),
                ),
                (1, 0, rust_entry.bytes / 4, Some(&1), true)
            );
        }

        #[test]
        fn selective_peeking_classifies_extensionless_script_and_binary() {
            let temp = TempDir::new().expect("tempdir");
            let root = temp.path();

            write_file(
                root,
                "bin/run-tool",
                b"#!/usr/bin/env python3\nprint('hi')\n",
            );
            write_file(root, "bin/raw-blob", b"\x00\x01\x02\x03\xff");

            let out = execute_census_on_disk(&Caseload::new(), root, &CensusOptions::default())
                .expect("census succeeds");
            let census = out.census.expect("census populated");

            let by_path = |p: &str| {
                census
                    .entries
                    .iter()
                    .find(|e| e.path == p)
                    .expect("entry present")
            };

            let script = by_path("bin/run-tool");
            assert_eq!(script.content_class, ContentClass::Text);
            assert_eq!(script.shebang.as_deref(), Some("python3"));
            assert!(script.file_types.contains(&"python".to_string()));
            assert!(script.file_types.contains(&"programming".to_string()));

            let blob = by_path("bin/raw-blob");
            assert_eq!(blob.content_class, ContentClass::Binary);
            assert_eq!(blob.shebang, None);
            assert!(blob.file_types.is_empty());
        }

        #[test]
        fn fails_fast_on_malformed_scoped_file_types_yaml() {
            let temp = TempDir::new().expect("tempdir");
            let root = temp.path();
            write_file(
                root,
                ".canons/file-types.yaml",
                b"file-types:\n  rust:\n    - allow: \"**/*.rs\"\n",
            );

            let err = execute_census_on_disk(&Caseload::new(), root, &CensusOptions::default())
                .expect_err("shadowing built-in slug must fail");
            assert!(matches!(err, CensusError::Policy(_)));
        }
    }

    mod bounds_errors_and_acls {
        use super::*;

        #[test]
        fn empty_directory_returns_hydrated_empty_census() {
            let temp = TempDir::new().expect("tempdir");
            let out =
                execute_census_on_disk(&Caseload::new(), temp.path(), &CensusOptions::default())
                    .expect("empty dir succeeds");
            let census = out.census.expect("census populated");
            assert_eq!(census.total_files, 0);
            assert_eq!(census.total_bytes, 0);
            assert_eq!(census.text_files, 0);
            assert_eq!(census.text_bytes, 0);
            assert_eq!(census.estimated_text_tokens, 0);
            assert_eq!(census.binary_files, 0);
            assert_eq!(census.binary_bytes, 0);
            assert!(!census.truncated);
            assert!(census.entries.is_empty());
            assert!(census.directory_rollups.is_empty());
            assert!(census.inaccessible_entries.is_empty());

            let json = serde_json::to_string(&census).expect("serialize");
            assert!(json.contains("\"entries\":[]"));
            assert!(json.contains("\"directory_rollups\":[]"));
            assert!(json.contains("\"inaccessible_entries\":[]"));
        }

        #[test]
        fn enforces_max_files_truncation_and_max_depth() {
            let temp = TempDir::new().expect("tempdir");
            let root = temp.path();
            write_file(root, "a.rs", b"12345678");
            write_file(root, "b.rs", b"12345678");
            write_file(root, "sub/c.rs", b"12345678");
            write_file(root, "sub/deep/d.rs", b"12345678");

            let capped = execute_census_on_disk(
                &Caseload::new(),
                root,
                &CensusOptions {
                    max_files: NonZeroUsize::new(2).expect("non-zero"),
                    max_depth: None,
                },
            )
            .expect("capped census succeeds")
            .census
            .expect("census populated");
            assert!(capped.truncated);
            assert_eq!(capped.max_files_limit, 2);
            assert_eq!(capped.total_files, 2);
            assert_eq!(
                capped
                    .entries
                    .iter()
                    .map(|e| e.path.as_str())
                    .collect::<Vec<_>>(),
                vec!["a.rs", "b.rs"]
            );

            let depth_limited = execute_census_on_disk(
                &Caseload::new(),
                root,
                &CensusOptions {
                    max_files: DEFAULT_CENSUS_MAX_FILES_NONZERO,
                    max_depth: Some(NonZeroUsize::new(2).expect("non-zero")),
                },
            )
            .expect("depth-limited census succeeds")
            .census
            .expect("census populated");
            assert!(!depth_limited.truncated);
            assert_eq!(depth_limited.max_depth_limit, Some(2));
            assert_eq!(
                depth_limited
                    .entries
                    .iter()
                    .map(|e| e.path.as_str())
                    .collect::<Vec<_>>(),
                vec!["a.rs", "b.rs", "sub/c.rs"]
            );
        }

        #[test]
        fn fails_fast_on_missing_root_and_file_root() {
            let temp = TempDir::new().expect("tempdir");
            let missing = temp.path().join("does-not-exist");
            let err = execute_census_on_disk(&Caseload::new(), &missing, &CensusOptions::default())
                .expect_err("missing root fails");
            assert!(matches!(err, CensusError::MissingOrUnreadableRoot { .. }));
            assert!(err.to_string().contains("Verify the path exists"));

            let file_path = temp.path().join("single.rs");
            fs::write(&file_path, b"fn main() {}").expect("write file");
            let file_err =
                execute_census_on_disk(&Caseload::new(), &file_path, &CensusOptions::default())
                    .expect_err("non-directory root fails");
            assert!(matches!(file_err, CensusError::NotADirectory { .. }));
        }

        #[test]
        fn bound_resolution_precedence_and_validation() {
            assert_eq!(
                resolve_census_max_files(None, None).expect("default").get(),
                DEFAULT_CENSUS_MAX_FILES
            );
            assert_eq!(
                resolve_census_max_files(None, Some("250"))
                    .expect("env")
                    .get(),
                250
            );
            assert_eq!(
                resolve_census_max_files(NonZeroUsize::new(42), Some("250"))
                    .expect("cli wins")
                    .get(),
                42
            );
            assert!(matches!(
                resolve_census_max_files(None, Some("0")),
                Err(CensusError::InvalidBound {
                    name: ENV_CENSUS_MAX_FILES,
                    ..
                })
            ));
            assert!(matches!(
                resolve_census_max_depth(None, Some("0")),
                Err(CensusError::InvalidBound {
                    name: ENV_CENSUS_MAX_DEPTH,
                    ..
                })
            ));
            assert_eq!(
                resolve_census_max_depth(NonZeroUsize::new(3), Some("9"))
                    .expect("cli wins")
                    .map(NonZeroUsize::get),
                Some(3)
            );
        }

        #[cfg(unix)]
        #[test]
        fn skips_broken_symlinks_inaccessible_dirs_and_unreadable_files() {
            use std::os::unix::fs::{PermissionsExt, symlink};

            let temp = TempDir::new().expect("tempdir");
            let root = temp.path();

            write_file(root, "ok.rs", b"pub fn ok() {}\n");
            write_file(root, "known_unreadable.rs", b"pub fn secret() {}\n");
            write_file(root, "ambiguous_unreadable", b"hello\n");
            write_file(root, "locked_dir/hidden.rs", b"fn hidden() {}\n");
            symlink(root.join("missing-target"), root.join("dangling_link"))
                .expect("create symlink");

            fs::set_permissions(
                root.join("known_unreadable.rs"),
                fs::Permissions::from_mode(0o000),
            )
            .expect("chmod 000 known_unreadable.rs");
            fs::set_permissions(
                root.join("ambiguous_unreadable"),
                fs::Permissions::from_mode(0o000),
            )
            .expect("chmod 000 ambiguous_unreadable");
            fs::set_permissions(root.join("locked_dir"), fs::Permissions::from_mode(0o000))
                .expect("chmod 000 locked_dir");

            let result = execute_census_on_disk(&Caseload::new(), root, &CensusOptions::default());

            // Restore permissions so TempDir cleanup always succeeds.
            let _ = fs::set_permissions(root.join("locked_dir"), fs::Permissions::from_mode(0o755));
            let _ = fs::set_permissions(
                root.join("known_unreadable.rs"),
                fs::Permissions::from_mode(0o644),
            );
            let _ = fs::set_permissions(
                root.join("ambiguous_unreadable"),
                fs::Permissions::from_mode(0o644),
            );

            let census = result.expect("census succeeds").census.expect("census");
            let paths: Vec<&str> = census.entries.iter().map(|e| e.path.as_str()).collect();
            assert_eq!(paths, vec!["ok.rs"]);

            let inacc: Vec<(&str, CensusEntryKind, CensusInaccessibleReason)> = census
                .inaccessible_entries
                .iter()
                .map(|e| (e.path.as_str(), e.entry_kind, e.reason))
                .collect();
            assert_eq!(
                inacc,
                vec![
                    (
                        "ambiguous_unreadable",
                        CensusEntryKind::File,
                        CensusInaccessibleReason::PermissionDenied
                    ),
                    (
                        "dangling_link",
                        CensusEntryKind::Symlink,
                        CensusInaccessibleReason::BrokenSymlink
                    ),
                    (
                        "known_unreadable.rs",
                        CensusEntryKind::File,
                        CensusInaccessibleReason::PermissionDenied
                    ),
                    (
                        "locked_dir",
                        CensusEntryKind::Directory,
                        CensusInaccessibleReason::PermissionDenied
                    ),
                ]
            );
        }
    }
}
