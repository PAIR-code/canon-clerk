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
            b"file-types:\n  wgsl-shader:\n    - allow: \"**/*.wgsl\"\n",
        );
        write_file(root, "src/lib.rs", b"pub fn alpha() {}\n");
        write_file(root, "shaders/tri.wgsl", b"@vertex fn main() {}\n");
        write_file(root, "assets/logo.png", b"\x89PNG\r\n\x1a\n\x00\x00");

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
        assert!(rust_entry.file_types.contains(&"rust".to_string()));
        assert_eq!(rust_entry.shebang, None);

        let shader = by_path("shaders/tri.wgsl");
        assert_eq!(shader.content_class, ContentClass::Text);
        assert_eq!(shader.file_types, vec!["wgsl-shader"]);

        let logo = by_path("assets/logo.png");
        assert_eq!(logo.content_class, ContentClass::Binary);
        assert_eq!(logo.file_types, vec!["image"]);

        let rollup_dirs: Vec<&str> = census
            .directory_rollups
            .iter()
            .map(|r| r.directory.as_str())
            .collect();
        assert_eq!(rollup_dirs, vec![".canons", "assets", "shaders", "src"]);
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
        let out = execute_census_on_disk(&Caseload::new(), temp.path(), &CensusOptions::default())
            .expect("empty dir succeeds");
        let census = out.census.expect("census populated");
        assert_eq!(census.total_files, 0);
        assert_eq!(census.total_bytes, 0);
        assert_eq!(census.total_estimated_tokens, 0);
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
    fn skips_broken_symlinks_inaccessible_dirs_and_unreadable_ambiguous_files_while_zero_opening_known_text()
     {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let temp = TempDir::new().expect("tempdir");
        let root = temp.path();

        write_file(root, "ok.rs", b"pub fn ok() {}\n");
        write_file(root, "known_unreadable.rs", b"pub fn secret() {}\n");
        write_file(root, "ambiguous_unreadable", b"hello\n");
        write_file(root, "locked_dir/hidden.rs", b"fn hidden() {}\n");
        symlink(root.join("missing-target"), root.join("dangling_link")).expect("create symlink");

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
        // `known_unreadable.rs` is classified zero-open via `.rs` extension!
        assert_eq!(paths, vec!["known_unreadable.rs", "ok.rs"]);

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
                    "locked_dir",
                    CensusEntryKind::Directory,
                    CensusInaccessibleReason::PermissionDenied
                ),
            ]
        );
    }
}
