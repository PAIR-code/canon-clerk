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

//! Public `file-type:` classification API, lazy `text`/`binary` byte sniffer,
//! shebang interpreter extractor, and tag-hierarchy subsumption helpers (`SPEC.md` §4.2.3).

use super::file_type_catalog::FileTypeCatalog;
use super::path_chain::PathPolicyEntryError;
use super::path_chain_eval::FileExhibitContentProvider;
use serde_yaml::Value;

/// Maximum raw byte prefix inspected for lazy `text`/`binary` sniffing (`identify` / Git heuristic).
pub const MAX_BINARY_SNIFF_BYTES: usize = 8192;

/// Returns `true` when `slug` is a canonical `file-type` tag in the built-in catalog.
pub fn is_valid_file_type(slug: &str) -> bool {
    FileTypeCatalog::embedded().contains(slug)
}

/// Returns a suggested canonical `file-type` slug for an unknown input (via case normalization,
/// curated aliases, or Levenshtein edit distance ≤ 2), or `None` when no suggestion applies
/// (including for `"text"` and `"binary"`).
pub fn suggest_file_type(unknown: &str) -> Option<&'static str> {
    FileTypeCatalog::embedded().suggest_slug(unknown)
}

/// Returns `true` when `ancestor` equals `descendant` or transitively subsumes `descendant`
/// in the built-in `file-type` hierarchy (e.g., `"programming"` subsumes `"rust"`).
pub fn file_type_subsumes(ancestor: &str, descendant: &str) -> bool {
    FileTypeCatalog::embedded().subsumes(ancestor, descendant)
}

/// Returns `true` when every tag in `later` is subsumed by at least one tag in `earlier`.
pub fn file_type_set_subsumes(earlier: &[String], later: &[String]) -> bool {
    FileTypeCatalog::embedded().subsumes_set(earlier, later)
}

/// If `pattern` is a pure extension glob (e.g., `**/*.rs`, `src/**/*.{ts,tsx}`), returns
/// the canonical `file-type` slugs for every expanded branch; otherwise returns `None`.
pub fn infer_glob_file_types(pattern: &str) -> Option<Vec<String>> {
    FileTypeCatalog::embedded().infer_glob_file_types(pattern)
}

impl FileTypeCatalog {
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

    /// Returns `true` when `pattern` unconditionally targets files classified as `canon`,
    /// and `false` otherwise.
    pub fn glob_implies_canon(&self, pattern: &str) -> bool {
        if !self.contains("canon") {
            return false;
        }
        let trimmed = pattern.trim().trim_start_matches("./");
        let Some(basename) = trimmed.rsplit('/').next() else {
            return false;
        };
        !basename.contains(['{', '}']) && basename.ends_with(crate::canon::CANON_FILE_EXT)
    }
}

/// Returns `true` when `pattern` unconditionally targets files classified as `ci-config`
/// (e.g., literal CI config paths such as `.gitlab-ci.yml` or `Jenkinsfile`), and `false` otherwise.
pub fn glob_implies_ci_config(pattern: &str) -> bool {
    FileTypeCatalog::embedded().glob_implies_ci_config(pattern)
}

/// Returns `true` when `pattern` unconditionally targets files classified as `canon`
/// (e.g., `**/*.canon.md` or `.canons/rule.canon.md`), and `false` otherwise.
pub fn glob_implies_canon(pattern: &str) -> bool {
    FileTypeCatalog::embedded().glob_implies_canon(pattern)
}

/// Evaluates whether `scope_rel_path` matches any canonical tag in `required_tags` (`SPEC.md` §4.2.3).
pub fn matches_file_types<F>(
    scope_rel_path: &str,
    required_tags: &[String],
    load_raw_head: &mut F,
) -> bool
where
    F: FnMut() -> Option<Vec<u8>>,
{
    FileTypeCatalog::embedded().matches_tags(scope_rel_path, required_tags, load_raw_head)
}

/// Returns `true` when `scope_rel_path` matches any canonical tag in `required_tags` using
/// `provider` for lazy raw-head and full UTF-8 content lookups, and `false` otherwise
/// (`SPEC.md` §4.2.3).
pub fn matches_file_types_with_provider<P: FileExhibitContentProvider>(
    scope_rel_path: &str,
    required_tags: &[String],
    provider: &mut P,
) -> bool {
    FileTypeCatalog::embedded().matches_tags_with_provider(scope_rel_path, required_tags, provider)
}

/// Parses an optional `file-type:` field from a policy chain YAML mapping.
pub(super) fn parse_optional_file_types(
    mapping: &serde_yaml::Mapping,
    validate_slugs: bool,
) -> Result<Option<Vec<String>>, PathPolicyEntryError> {
    let Some(val) = mapping.get(Value::String("file-type".to_string())) else {
        return Ok(None);
    };
    let raw_tags = match val {
        Value::String(s) => {
            if s.trim().is_empty() {
                return Err(PathPolicyEntryError::EmptyFileType);
            }
            vec![s.trim().to_string()]
        }
        Value::Sequence(seq) => {
            if seq.is_empty() {
                return Err(PathPolicyEntryError::EmptyFileType);
            }
            let mut out = Vec::with_capacity(seq.len());
            for item in seq {
                let Some(s) = item.as_str() else {
                    return Err(PathPolicyEntryError::InvalidFileTypeType);
                };
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    return Err(PathPolicyEntryError::EmptyFileType);
                }
                out.push(trimmed.to_string());
            }
            out
        }
        _ => return Err(PathPolicyEntryError::InvalidFileTypeType),
    };
    if validate_slugs {
        validate_file_type_list(&raw_tags)?;
    }
    Ok(Some(raw_tags))
}

/// Validates that every slug in `tags` is non-empty and exists in the built-in catalog.
pub(super) fn validate_file_type_list(tags: &[String]) -> Result<(), PathPolicyEntryError> {
    FileTypeCatalog::embedded().validate_file_type_list(tags)
}

/// Returns `true` when `bytes` (up to [`MAX_BINARY_SNIFF_BYTES`]) contain a NUL byte or invalid UTF-8.
pub fn is_binary_bytes(bytes: &[u8]) -> bool {
    let prefix = if bytes.len() > MAX_BINARY_SNIFF_BYTES {
        &bytes[..MAX_BINARY_SNIFF_BYTES]
    } else {
        bytes
    };
    if prefix.contains(&0) {
        return true;
    }
    match std::str::from_utf8(prefix) {
        Ok(_) => false,
        Err(err) => !(bytes.len() > MAX_BINARY_SNIFF_BYTES && err.error_len().is_none()),
    }
}

pub(super) fn extract_shebang_interpreter(after_hashbang: &str) -> Option<&str> {
    let mut parts = after_hashbang.split_whitespace();
    let first = parts.next()?;
    let cmd = first.rsplit('/').next().unwrap_or(first);
    if cmd == "env" {
        for tok in parts {
            if tok.starts_with('-') || tok.contains('=') {
                continue;
            }
            return Some(tok.rsplit('/').next().unwrap_or(tok));
        }
        return None;
    }
    Some(cmd)
}

pub(super) fn levenshtein(a: &str, b: &str) -> usize {
    let b_chars: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b_chars.len()).collect();
    let mut curr = vec![0; b_chars.len() + 1];
    for (i, ca) in a.chars().enumerate() {
        curr[0] = i + 1;
        for (j, &cb) in b_chars.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b_chars.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::file_type_catalog::FileTypeCatalogError;

    mod catalog_validation {
        use super::*;

        #[test]
        fn test_builtin_catalog_loads_and_retires_text_binary() {
            let catalog = FileTypeCatalog::embedded();
            assert!(catalog.contains("rust"));
            assert!(catalog.contains("programming"));
            assert!(catalog.contains("canon"));
            assert!(catalog.contains("ci-config"));
            assert!(catalog.contains("test-code"));
            assert!(!catalog.contains("text"));
            assert!(!catalog.contains("binary"));
            assert_eq!(catalog.slugs().count(), 62);
        }

        #[test]
        fn test_dag_cycle_detection_and_invalid_catalog_errors() {
            let self_cycle = "file-types:\n  a:\n    - allow: all\n      file-type: a\n";
            assert!(matches!(
                FileTypeCatalog::parse(self_cycle),
                Err(FileTypeCatalogError::Cycle { path }) if path == vec!["a", "a"]
            ));

            let two_cycle = "file-types:\n  a:\n    - allow: all\n      file-type: b\n  b:\n    - allow: all\n      file-type: a\n";
            assert!(matches!(
                FileTypeCatalog::parse(two_cycle),
                Err(FileTypeCatalogError::Cycle { path }) if path.len() == 3 && path.first() == path.last()
            ));

            let unknown_ref = "file-types:\n  a:\n    - allow: all\n      file-type: missing\n";
            assert!(matches!(
                FileTypeCatalog::parse(unknown_ref),
                Err(FileTypeCatalogError::UnknownFileTypeRef { slug, target })
                    if slug == "a" && target == "missing"
            ));

            let colliding_alias =
                "file-types:\n  rust:\n    - allow: '**/*.rs'\naliases:\n  rust: rust\n";
            assert!(matches!(
                FileTypeCatalog::parse(colliding_alias),
                Err(FileTypeCatalogError::InvalidAlias { alias, .. }) if alias == "rust"
            ));
        }

        #[test]
        fn test_intervening_deny_blocks_inferred_subsumption() {
            let yaml = r#"
file-types:
  rust:
    - allow: "**/*.rs"
  non-generated-rust:
    - deny: "**/generated/**"
    - allow: all
      file-type: rust
  all-rust:
    - allow: all
      file-type: rust
"#;
            let cat = FileTypeCatalog::parse(yaml).expect("valid catalog");
            assert!(cat.subsumes("all-rust", "rust"));
            assert!(!cat.subsumes("non-generated-rust", "rust"));
        }

        #[test]
        fn test_misplaced_modifier_prefixes_rejected_in_file_types_yaml() {
            let misplaced_ft = "file-types:\n  custom:\n    - allow: \"file-type:rust\"\n";
            let err = FileTypeCatalog::parse(misplaced_ft).expect_err("must reject file-type:");
            let msg = err.to_string();
            assert!(
                msg.contains("use `allow: all` with sibling `file-type: rust` instead"),
                "unexpected message: {msg}"
            );

            let misplaced_re = "file-types:\n  custom:\n    - deny: \"match-re:^//\"\n";
            let err = FileTypeCatalog::parse(misplaced_re).expect_err("must reject match-re:");
            let msg = err.to_string();
            assert!(
                msg.contains("use `deny: all` with sibling `match-regex: ^//` instead"),
                "unexpected message: {msg}"
            );

            let misplaced_sem =
                "file-types:\n  custom:\n    - allow: \"semantic-class:doc:readme\"\n";
            let err =
                FileTypeCatalog::parse(misplaced_sem).expect_err("must reject semantic-class:");
            let msg = err.to_string();
            assert!(
                msg.contains("forbidden in `file-types.yaml` catalogs"),
                "unexpected message: {msg}"
            );
            assert!(
                !msg.contains("with sibling `semantic-class:"),
                "must not suggest forbidden sibling semantic-class in file-types.yaml: {msg}"
            );
        }
    }

    mod subsumption {
        use super::*;

        #[test]
        fn test_subsumption_and_glob_inference() {
            assert!(file_type_subsumes("programming", "rust"));
            assert!(file_type_subsumes("static-typed", "rust"));
            assert!(file_type_subsumes("programming", "bash"));
            assert!(file_type_subsumes("shell", "bash"));
            assert!(!file_type_subsumes("static-typed", "python"));
            assert!(file_type_subsumes("markup", "svg"));

            assert_eq!(
                infer_glob_file_types("**/*.rs"),
                Some(vec!["rust".to_string()])
            );
            assert_eq!(
                infer_glob_file_types("src/**/*.{ts,tsx}"),
                Some(vec!["typescript".to_string()])
            );
            assert_eq!(infer_glob_file_types("**/tests/**"), None);
        }
    }

    mod classification {
        use super::*;

        #[test]
        fn test_shebang_zero_io_and_case_sensitivity() {
            let mut called = false;
            let prog = vec!["programming".to_string()];
            assert!(matches_file_types("src/lib.rs", &prog, &mut || {
                called = true;
                None
            }));
            assert!(!called);

            // Case-insensitive extension, case-sensitive filename
            assert!(matches_file_types(
                "src/LIB.RS",
                &["rust".to_string()],
                &mut || None
            ));
            assert!(matches_file_types(
                "Dockerfile",
                &["dockerfile".to_string()],
                &mut || None
            ));
            assert!(!matches_file_types(
                "dockerfile",
                &["dockerfile".to_string()],
                &mut || None
            ));

            let bash_bytes = b"#!/usr/bin/env bash\necho hi\n";
            for tag in ["bash", "shell", "programming"] {
                assert!(matches_file_types(
                    "scripts/deploy",
                    &[tag.to_string()],
                    &mut || Some(bash_bytes.to_vec())
                ));
            }
            let custom_bytes = b"#!/usr/bin/env -S custom-tool --flag\nrun\n";
            assert!(matches_file_types("bin/custom", &prog, &mut || Some(
                custom_bytes.to_vec()
            )));
            assert!(!matches_file_types(
                "bin/custom",
                &["shell".to_string()],
                &mut || Some(custom_bytes.to_vec())
            ));
        }
    }

    mod alias_suggestions {
        use super::*;

        #[test]
        fn test_suggestions_for_cold_boot_aliases_and_typos() {
            assert_eq!(suggest_file_type("ts"), Some("typescript"));
            assert_eq!(suggest_file_type("py"), Some("python"));
            assert_eq!(suggest_file_type("c++"), Some("cpp"));
            assert_eq!(suggest_file_type("Rust"), Some("rust"));
            assert_eq!(suggest_file_type("programing"), Some("programming"));
            assert_eq!(suggest_file_type("ci"), Some("ci-config"));
            assert_eq!(suggest_file_type("text"), None);
            assert_eq!(suggest_file_type("binary"), None);
            assert_eq!(suggest_file_type("totally-unknown-xyz"), None);
        }
    }

    mod ci_config {
        use super::*;

        #[test]
        fn test_ci_config_positive_and_negative_paths() {
            let ci = vec!["ci-config".to_string()];
            let positive = [
                ".github/workflows/ci.yml",
                ".github/workflows/release.YAML",
                ".github/actions/action.yml",
                ".github/actions/setup/action.yaml",
                ".github/actions/nested/sub/action.yml",
                ".gitlab-ci.yml",
                ".circleci/config.yml",
                "azure-pipelines.yml",
                "Jenkinsfile",
                "services/api/Jenkinsfile",
                ".buildkite/pipeline.yml",
                ".buildkite/pipeline-deploy.yaml",
                "bitbucket-pipelines.yml",
                ".woodpecker/test.yml",
                ".woodpecker/build.yaml",
                ".woodpecker.yml",
                ".drone.yml",
                ".travis.yml",
            ];
            for path in positive {
                let mut io_called = false;
                assert!(
                    matches_file_types(path, &ci, &mut || {
                        io_called = true;
                        None
                    }),
                    "expected ci-config match for {path}"
                );
                assert!(!io_called, "ci-config must not trigger I/O for {path}");
            }

            let negative = [
                ".github/scripts/check.py",
                ".github/dependabot.yml",
                ".github/ISSUE_TEMPLATE/bug.yml",
                ".github/workflows/sub/nested.yml",
                ".github/workflows/script.py",
                ".github/actions/setup/helper.yml",
                ".buildkite/other.yml",
                ".buildkite/sub/pipeline.yml",
                ".woodpecker/sub/test.yml",
                "scripts/check.sh",
                "scripts/ci.py",
                "ci/deploy.sh",
                "Makefile",
                "Cargo.toml",
                "pom.xml",
                "BUILD.bazel",
                "package.json",
            ];
            for path in negative {
                let mut io_called = false;
                assert!(
                    !matches_file_types(path, &ci, &mut || {
                        io_called = true;
                        None
                    }),
                    "unexpected ci-config match for {path}"
                );
                assert!(!io_called, "ci-config must not trigger I/O for {path}");
            }
        }

        #[test]
        fn test_ci_config_subsumption_and_orthogonality() {
            assert!(file_type_subsumes("ci-config", "ci-config"));
            assert!(!file_type_subsumes("data", "ci-config"));
            assert!(!file_type_subsumes("programming", "ci-config"));

            // Orthogonality: primary format/language tags still match alongside ci-config
            for tag in ["ci-config", "yaml", "data"] {
                assert!(matches_file_types(
                    ".github/workflows/ci.yml",
                    &[tag.to_string()],
                    &mut || None
                ));
            }
            for tag in ["ci-config", "groovy", "programming"] {
                assert!(matches_file_types(
                    "Jenkinsfile",
                    &[tag.to_string()],
                    &mut || None
                ));
            }
            assert!(glob_implies_ci_config(".gitlab-ci.yml"));
            assert!(glob_implies_ci_config("Jenkinsfile"));
            assert!(glob_implies_ci_config("**/Jenkinsfile"));
            assert!(!glob_implies_ci_config(".github/workflows/**"));
        }
    }

    mod test_code {
        use super::*;

        #[test]
        fn test_test_code_static_positive_and_negative() {
            let tc = vec!["test-code".to_string()];
            assert!(is_valid_file_type("test-code"));
            for alias in ["test", "tests", "test-file", "test-source"] {
                assert_eq!(suggest_file_type(alias), Some("test-code"));
            }

            let positive_zero_io = [
                "web/app.test.ts",
                "web/app.spec.tsx",
                "pkg/api_test.go",
                "py/test_api.py",
                "java/UserTest.java",
                "dotnet/OrderTests.cs",
                "java/PaymentIT.java",
                "scripts/cli.bats",
                "tests/integration/common.rs",
                "test/helper.py",
                "__tests__/widget.js",
                "spec/models/user_spec.rb",
            ];
            for path in positive_zero_io {
                let mut io_called = false;
                assert!(
                    matches_file_types(path, &tc, &mut || {
                        io_called = true;
                        None
                    }),
                    "expected zero-I/O test-code match for {path}"
                );
                assert!(!io_called, "test-code must not trigger I/O for {path}");
            }

            let negative_zero_io = [
                "src/main.py",
                "web/app.ts",
                "pkg/api.go",
                "src/attest.py",
                "tests/README.md",
                "tests/fixtures/sample.rs",
                "tests/__fixtures__/helper.ts",
                "pkg/testdata/golden.go",
                "web/__snapshots__/app.test.ts.snap",
                "web/app.test.snap",
                "tests/data.json",
                "tests/logo.png",
                "tests/page.html",
                "src/foo.test.json",
                "src/foo.test.md",
            ];
            for path in negative_zero_io {
                let mut io_called = false;
                assert!(
                    !matches_file_types(path, &tc, &mut || {
                        io_called = true;
                        None
                    }),
                    "unexpected test-code match for {path}"
                );
                assert!(!io_called, "test-code must not trigger I/O for {path}");
            }
        }

        #[test]
        fn test_test_code_lazy_head_and_rust_inline_beyond_8kib() {
            struct SplitProvider {
                head: Option<Vec<u8>>,
                content: Option<String>,
                head_calls: usize,
                content_calls: usize,
            }
            impl FileExhibitContentProvider for SplitProvider {
                fn load_raw_head(&mut self) -> Option<Vec<u8>> {
                    self.head_calls += 1;
                    self.head.clone()
                }
                fn load_content(&mut self) -> Option<&str> {
                    self.content_calls += 1;
                    self.content.as_deref()
                }
            }

            let tc = vec!["test-code".to_string()];

            // Unknown-extension binary file inside tests/ is denied via 8 KiB head only.
            let mut bin_prov = SplitProvider {
                head: Some(vec![0x7f, b'E', b'L', b'F', 0x00]),
                content: None,
                head_calls: 0,
                content_calls: 0,
            };
            assert!(!matches_file_types_with_provider(
                "tests/blob.bin",
                &tc,
                &mut bin_prov
            ));
            assert_eq!(bin_prov.head_calls, 1);
            assert_eq!(bin_prov.content_calls, 0);

            // Unknown-extension UTF-8 script inside tests/ is allowed via 8 KiB head only.
            let mut dsl_prov = SplitProvider {
                head: Some(b"assert_eq 1 1\n".to_vec()),
                content: None,
                head_calls: 0,
                content_calls: 0,
            };
            assert!(matches_file_types_with_provider(
                "tests/custom.dsl",
                &tc,
                &mut dsl_prov
            ));
            assert_eq!(dsl_prov.head_calls, 1);
            assert_eq!(dsl_prov.content_calls, 0);

            // Rust file > 8 KiB with #[cfg(test)] at the bottom must match via full content scan.
            let padding = "// production line\n".repeat(600); // > 11 KiB
            let full_rs = format!("{padding}\n#[cfg(test)]\nmod tests {{}}\n");
            let mut rs_prov = SplitProvider {
                head: Some(full_rs.as_bytes()[..MAX_BINARY_SNIFF_BYTES].to_vec()),
                content: Some(full_rs),
                head_calls: 0,
                content_calls: 0,
            };
            assert!(matches_file_types_with_provider(
                "src/policy/mod.rs",
                &tc,
                &mut rs_prov
            ));
            assert_eq!(rs_prov.head_calls, 0);
            assert_eq!(rs_prov.content_calls, 1);

            // Rust production-only file without #[cfg(test)] / #[test] does not match.
            let mut prod_rs = SplitProvider {
                head: Some(b"pub fn add(a: i32, b: i32) -> i32 { a + b }\n".to_vec()),
                content: Some("pub fn add(a: i32, b: i32) -> i32 { a + b }\n".to_string()),
                head_calls: 0,
                content_calls: 0,
            };
            assert!(!matches_file_types_with_provider(
                "src/math.rs",
                &tc,
                &mut prod_rs
            ));
            assert_eq!(prod_rs.content_calls, 1);

            // Orthogonality & subsumption: test-code is orthogonal to programming/rust.
            assert!(file_type_subsumes("test-code", "test-code"));
            assert!(!file_type_subsumes("programming", "test-code"));
            assert!(!file_type_subsumes("test-code", "rust"));
        }
    }

    mod canon_trait {
        use super::*;

        #[test]
        fn test_canon_role_trait_matching_and_aliases() {
            let canon = vec!["canon".to_string()];
            assert!(is_valid_file_type("canon"));
            for alias in ["canons", "canon-file"] {
                assert_eq!(suggest_file_type(alias), Some("canon"));
            }

            for path in [
                ".canons/rule.canon.md",
                "canons/standard/api-design/rule.canon.md",
                "packages/web/.canons/local.canon.md",
                "rule.canon.md",
                "rule.canon.MD",
            ] {
                let mut io_called = false;
                assert!(
                    matches_file_types(path, &canon, &mut || {
                        io_called = true;
                        None
                    }),
                    "expected canon match for {path}"
                );
                assert!(!io_called, "canon must not trigger I/O for {path}");
            }

            for path in [
                "README.md",
                ".canons/README.md",
                ".canons/policy-chains.yaml",
                "docs/canon.md",
                "src/canon.rs",
            ] {
                assert!(
                    !matches_file_types(path, &canon, &mut || None),
                    "unexpected canon match for {path}"
                );
            }
        }

        #[test]
        fn test_canon_role_trait_orthogonality_and_glob_implication() {
            // Orthogonal composition: .canon.md files still match markdown and prose.
            for tag in ["canon", "markdown", "prose"] {
                assert!(matches_file_types(
                    ".canons/rule.canon.md",
                    &[tag.to_string()],
                    &mut || None
                ));
            }
            assert!(file_type_subsumes("canon", "canon"));
            assert!(!file_type_subsumes("prose", "canon"));
            assert!(!file_type_subsumes("markdown", "canon"));
            assert!(!file_type_subsumes("canon", "markdown"));

            assert!(glob_implies_canon("**/*.canon.md"));
            assert!(glob_implies_canon("canons/**/*.canon.md"));
            assert!(glob_implies_canon(".canons/rule.canon.md"));
            assert!(!glob_implies_canon("**/*.md"));
            assert!(!glob_implies_canon("canons/**"));
        }
    }
}
