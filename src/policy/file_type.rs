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

//! Declarative `file-type:` classification API backed by embedded `builtins/file-types.yaml`,
//! lazy `text`/`binary` byte sniffer, shebang interpreter extractor, and chain-inferred
//! tag-hierarchy subsumption helpers (`SPEC.md` §4.2.3).

use super::file_type_catalog::FileTypeCatalog;
use super::path_chain::PathPolicyEntryError;
use serde_yaml::Value;

/// Maximum raw byte prefix inspected for lazy `text`/`binary` sniffing (`identify` / Git heuristic).
pub const MAX_BINARY_SNIFF_BYTES: usize = 8192;

/// Returns `true` when `slug` is a canonical `file-type` tag in the built-in catalog.
pub fn is_valid_file_type(slug: &str) -> bool {
    FileTypeCatalog::builtin().contains(slug)
}

/// Returns a suggested canonical `file-type` slug for an unknown input (via case normalization,
/// curated `aliases:` from `builtins/file-types.yaml`, or Levenshtein edit distance ≤ 2).
///
/// Returns `None` for retired content classes (`"text"` and `"binary"`), which receive a
/// dedicated `validate` hint directing authors to `content-class:`.
pub fn suggest_file_type(unknown: &str) -> Option<&'static str> {
    let lower = unknown.trim().to_ascii_lowercase();
    if matches!(lower.as_str(), "text" | "binary") {
        return None;
    }
    let catalog = FileTypeCatalog::builtin();
    if let Some(slug) = catalog.get_slug(&lower) {
        return Some(slug);
    }
    if let Some(target) = catalog.alias_target(&lower) {
        return Some(target);
    }
    let mut best: Option<(&'static str, usize)> = None;
    for slug in catalog.slugs() {
        let dist = levenshtein(&lower, slug);
        if dist <= 2 && best.is_none_or(|(_, best_d)| dist < best_d) {
            best = Some((slug, dist));
        }
    }
    best.map(|(slug, _)| slug)
}

/// Returns `true` when `ancestor` equals `descendant` or transitively subsumes `descendant`
/// via unconditional `allow: all` `file-type:` edges in `builtins/file-types.yaml`
/// (e.g., `"programming"` subsumes `"rust"`).
pub fn file_type_subsumes(ancestor: &str, descendant: &str) -> bool {
    FileTypeCatalog::builtin().subsumes(ancestor, descendant)
}

/// Returns `true` when every tag in `later` is subsumed by at least one tag in `earlier`.
pub fn file_type_set_subsumes(earlier: &[String], later: &[String]) -> bool {
    !later.is_empty()
        && later
            .iter()
            .all(|l| earlier.iter().any(|e| file_type_subsumes(e, l)))
}

/// If `pattern` is a pure extension glob (e.g., `**/*.rs`, `src/**/*.{ts,tsx}`), returns
/// the canonical `file-type` slugs for every expanded branch; otherwise returns `None`.
pub fn infer_glob_file_types(pattern: &str) -> Option<Vec<String>> {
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
    let catalog = FileTypeCatalog::builtin();
    let mut slugs = Vec::with_capacity(exts.len());
    for ext in exts {
        if ext.is_empty() || !ext.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        let slug = catalog.lookup_extension(&ext.to_ascii_lowercase())?;
        if !slugs.iter().any(|s| s == slug) {
            slugs.push(slug.to_string());
        }
    }
    Some(slugs)
}

/// Returns `true` when `pattern` unconditionally targets files classified as `ci-config`
/// (e.g., literal CI config paths such as `.gitlab-ci.yml` or `Jenkinsfile`).
pub fn glob_implies_ci_config(pattern: &str) -> bool {
    let trimmed = pattern.trim().trim_start_matches("./");
    if trimmed == "**/Jenkinsfile" {
        return true;
    }
    if trimmed.contains(['*', '?', '[', '{']) {
        return false;
    }
    matches_file_types(trimmed, &["ci-config".to_string()], &mut || None)
}

/// Evaluates whether a target file matches any canonical tag in `required_tags` using
/// the declarative `builtins/file-types.yaml` policy chains (`SPEC.md` §4.2.3).
pub fn matches_file_types<F>(
    scope_rel_path: &str,
    required_tags: &[String],
    load_raw_head: &mut F,
) -> bool
where
    F: FnMut() -> Option<Vec<u8>>,
{
    FileTypeCatalog::builtin().matches_tags(scope_rel_path, required_tags, load_raw_head)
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
    if tags.is_empty() {
        return Err(PathPolicyEntryError::EmptyFileType);
    }
    for tag in tags {
        let trimmed = tag.trim();
        if trimmed.is_empty() {
            return Err(PathPolicyEntryError::EmptyFileType);
        }
        if !is_valid_file_type(trimmed) {
            return Err(PathPolicyEntryError::UnknownFileType {
                slug: trimmed.to_string(),
                suggestion: suggest_file_type(trimmed),
            });
        }
    }
    Ok(())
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

fn levenshtein(a: &str, b: &str) -> usize {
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
            let catalog = FileTypeCatalog::builtin();
            assert!(catalog.contains("rust"));
            assert!(catalog.contains("programming"));
            assert!(catalog.contains("ci-config"));
            assert!(!catalog.contains("text"));
            assert!(!catalog.contains("binary"));
            assert_eq!(catalog.slugs().count(), 60);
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
}
