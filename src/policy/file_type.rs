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

//! Single-source-of-truth `file-type:` classification engine, shebang resolver,
//! lazy `text`/`binary` byte sniffer, and tag-hierarchy subsumption helpers (`SPEC.md` §4.2.3).

use super::file_type_registry::{ALIAS_HINTS, FILE_TYPE_SPECS, FileTypeSpec, is_ci_config_path};
use super::path_chain::PathPolicyEntryError;
use serde_yaml::Value;

/// Maximum raw byte prefix inspected for lazy `text`/`binary` sniffing (`identify` / Git heuristic).
pub const MAX_BINARY_SNIFF_BYTES: usize = 8192;

/// Returns `true` when `slug` is a canonical `file-type` tag in the v1 registry.
pub fn is_valid_file_type(slug: &str) -> bool {
    FILE_TYPE_SPECS.iter().any(|spec| spec.slug == slug)
}

/// Returns a suggested canonical `file-type` slug for an unknown input (via case normalization,
/// curated alias hints, or Levenshtein edit distance ≤ 2).
pub fn suggest_file_type(unknown: &str) -> Option<&'static str> {
    let lower = unknown.trim().to_ascii_lowercase();
    if let Some(spec) = FILE_TYPE_SPECS.iter().find(|s| s.slug == lower) {
        return Some(spec.slug);
    }
    if let Some(&(_, target)) = ALIAS_HINTS.iter().find(|&&(alias, _)| alias == lower) {
        return Some(target);
    }
    let mut best: Option<(&'static str, usize)> = None;
    for spec in FILE_TYPE_SPECS {
        let dist = levenshtein(&lower, spec.slug);
        if dist <= 2 && best.is_none_or(|(_, best_d)| dist < best_d) {
            best = Some((spec.slug, dist));
        }
    }
    best.map(|(slug, _)| slug)
}

/// Returns `true` when `ancestor` equals `descendant` or is a transitive parent of `descendant`
/// in the static `file-type` tag DAG (e.g., `"programming"` subsumes `"rust"`).
pub fn file_type_subsumes(ancestor: &str, descendant: &str) -> bool {
    if ancestor == descendant {
        return true;
    }
    let Some(spec) = find_spec(descendant) else {
        return false;
    };
    spec.parents
        .iter()
        .any(|&parent| file_type_subsumes(ancestor, parent))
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
    let mut slugs = Vec::with_capacity(exts.len());
    for ext in exts {
        if ext.is_empty() || !ext.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        let slug = lookup_extension(&ext.to_ascii_lowercase())?;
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
    is_ci_config_path(trimmed)
}

/// Evaluates whether a target file matches any canonical tag in `required_tags`,
/// following the short-circuit cost order in `SPEC.md` §4.2.3:
/// static role-trait & filename/extension table lookup → extensionless line-1 `#!` shebang peek → lazy 8 KiB `text`/`binary` sniff.
pub fn matches_file_types<F>(
    scope_rel_path: &str,
    required_tags: &[String],
    load_raw_head: &mut F,
) -> bool
where
    F: FnMut() -> Option<Vec<u8>>,
{
    if is_ci_config_path(scope_rel_path)
        && required_tags
            .iter()
            .any(|req| file_type_subsumes(req, "ci-config"))
    {
        return true;
    }
    match classify_path_table(scope_rel_path) {
        TableClassification::Known(slug) => required_tags
            .iter()
            .any(|req| file_type_subsumes(req, slug)),
        TableClassification::Extensionless => eval_extensionless(required_tags, load_raw_head),
        TableClassification::UnknownExtension => {
            eval_unknown_extension(required_tags, load_raw_head)
        }
    }
}

/// Parses an optional `file-type:` field from a `trigger-policy-chain` YAML mapping.
pub(super) fn parse_optional_file_types(
    mapping: &serde_yaml::Mapping,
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
    validate_file_type_list(&raw_tags)?;
    Ok(Some(raw_tags))
}

/// Validates that every slug in `tags` is non-empty and exists in the canonical v1 registry.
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

enum TableClassification {
    Known(&'static str),
    Extensionless,
    UnknownExtension,
}

fn classify_path_table(rel_path: &str) -> TableClassification {
    let basename = rel_path.rsplit('/').next().unwrap_or(rel_path);
    if let Some(slug) = lookup_filename(basename) {
        return TableClassification::Known(slug);
    }
    let search_part = basename.strip_prefix('.').unwrap_or(basename);
    let Some((_, ext)) = search_part.rsplit_once('.') else {
        return TableClassification::Extensionless;
    };
    if ext.is_empty() {
        return TableClassification::Extensionless;
    }
    let lower_ext = ext.to_ascii_lowercase();
    if let Some(slug) = lookup_extension(&lower_ext) {
        TableClassification::Known(slug)
    } else {
        TableClassification::UnknownExtension
    }
}

fn eval_extensionless<F>(required_tags: &[String], load_raw_head: &mut F) -> bool
where
    F: FnMut() -> Option<Vec<u8>>,
{
    let needs_shebang = required_tags.iter().any(|t| can_match_shebang(t));
    let needs_content_class = required_tags.iter().any(|t| t == "text" || t == "binary");
    if !needs_shebang && !needs_content_class {
        return false;
    }
    let Some(bytes) = load_raw_head() else {
        return false;
    };
    if is_binary_bytes(&bytes) {
        return required_tags.iter().any(|t| t == "binary");
    }
    if required_tags.iter().any(|t| t == "text") {
        return true;
    }
    if !needs_shebang {
        return false;
    }
    let Some(shebang_slug) = classify_shebang_bytes(&bytes) else {
        return false;
    };
    required_tags
        .iter()
        .any(|req| file_type_subsumes(req, shebang_slug))
}

fn eval_unknown_extension<F>(required_tags: &[String], load_raw_head: &mut F) -> bool
where
    F: FnMut() -> Option<Vec<u8>>,
{
    let wants_text = required_tags.iter().any(|t| t == "text");
    let wants_binary = required_tags.iter().any(|t| t == "binary");
    if !wants_text && !wants_binary {
        return false;
    }
    let Some(bytes) = load_raw_head() else {
        return false;
    };
    if is_binary_bytes(&bytes) {
        wants_binary
    } else {
        wants_text
    }
}

fn can_match_shebang(tag: &str) -> bool {
    if matches!(tag, "programming" | "text" | "shell") {
        return true;
    }
    find_spec(tag).is_some_and(|spec| !spec.shebangs.is_empty())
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

fn classify_shebang_bytes(bytes: &[u8]) -> Option<&'static str> {
    if !bytes.starts_with(b"#!") {
        return None;
    }
    let line_end = bytes
        .iter()
        .position(|&b| b == b'\n' || b == b'\r')
        .unwrap_or(bytes.len());
    let first_line = std::str::from_utf8(&bytes[2..line_end]).ok()?.trim();
    if first_line.is_empty() {
        return None;
    }
    let interp = extract_shebang_interpreter(first_line)?;
    Some(lookup_shebang(interp).unwrap_or("programming"))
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

fn find_spec(slug: &str) -> Option<&'static FileTypeSpec> {
    FILE_TYPE_SPECS.iter().find(|spec| spec.slug == slug)
}

fn lookup_extension(lower_ext: &str) -> Option<&'static str> {
    FILE_TYPE_SPECS
        .iter()
        .find(|spec| spec.extensions.contains(&lower_ext))
        .map(|spec| spec.slug)
}

fn lookup_filename(basename: &str) -> Option<&'static str> {
    FILE_TYPE_SPECS
        .iter()
        .find(|spec| spec.filenames.contains(&basename))
        .map(|spec| spec.slug)
}

fn lookup_shebang(interp: &str) -> Option<&'static str> {
    if let Some(spec) = FILE_TYPE_SPECS
        .iter()
        .find(|spec| spec.shebangs.contains(&interp))
    {
        return Some(spec.slug);
    }
    let base = interp.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    if base.is_empty() || base == interp {
        return None;
    }
    FILE_TYPE_SPECS
        .iter()
        .find(|spec| spec.shebangs.contains(&base))
        .map(|spec| spec.slug)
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

    mod registry_invariants {
        use super::*;
        use std::collections::BTreeSet;

        #[test]
        fn test_registry_invariants() {
            let mut slugs = BTreeSet::new();
            let mut exts = BTreeSet::new();
            for spec in FILE_TYPE_SPECS {
                assert!(slugs.insert(spec.slug), "duplicate slug {}", spec.slug);
                assert_eq!(spec.slug, spec.slug.to_ascii_lowercase());
                for &parent in spec.parents {
                    assert!(
                        is_valid_file_type(parent),
                        "unknown parent {parent} on {}",
                        spec.slug
                    );
                }
                for &ext in spec.extensions {
                    assert_eq!(ext, ext.to_ascii_lowercase());
                    assert!(exts.insert(ext), "duplicate extension {ext}");
                }
            }
            for &(_, target) in ALIAS_HINTS {
                assert!(is_valid_file_type(target), "invalid alias target {target}");
            }
        }
    }

    mod subsumption {
        use super::*;

        #[test]
        fn test_subsumption_and_glob_inference() {
            assert!(file_type_subsumes("text", "rust"));
            assert!(file_type_subsumes("programming", "rust"));
            assert!(file_type_subsumes("static-typed", "rust"));
            assert!(file_type_subsumes("programming", "bash"));
            assert!(file_type_subsumes("shell", "bash"));
            assert!(!file_type_subsumes("static-typed", "python"));
            assert!(!file_type_subsumes("binary", "svg"));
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
        fn test_shebang_and_binary_classification() {
            let mut called = false;
            let prog = vec!["programming".to_string()];
            assert!(matches_file_types("src/lib.rs", &prog, &mut || {
                called = true;
                None
            }));
            assert!(!called);

            let bash_bytes = b"#!/usr/bin/env bash\necho hi\n";
            for tag in ["bash", "shell", "programming", "text"] {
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

            let bin_bytes = b"\x7fELF\x00\x01\x02";
            assert!(matches_file_types(
                "out/app.custombin",
                &["binary".to_string()],
                &mut || Some(bin_bytes.to_vec())
            ));
            assert!(!matches_file_types(
                "out/app.custombin",
                &["text".to_string()],
                &mut || Some(bin_bytes.to_vec())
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
            assert!(file_type_subsumes("text", "ci-config"));
            assert!(file_type_subsumes("ci-config", "ci-config"));
            assert!(!file_type_subsumes("data", "ci-config"));
            assert!(!file_type_subsumes("programming", "ci-config"));

            // Orthogonality: primary format/language tags still match alongside ci-config
            for tag in ["ci-config", "yaml", "data", "text"] {
                assert!(matches_file_types(
                    ".github/workflows/ci.yml",
                    &[tag.to_string()],
                    &mut || None
                ));
            }
            for tag in ["ci-config", "groovy", "programming", "text"] {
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
