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

//! First-class leaf modifiers (`match-shebang:` and `content-class:`) for `trigger-policy-chain:`
//! entries (`SPEC.md` §4.2.3).

use super::file_type::{extract_shebang_interpreter, is_binary_bytes};
use super::path_chain::PathPolicyEntryError;
use serde::{Deserialize, Serialize};
use serde_yaml::Value;
use std::fmt;

/// Lazy 8 KiB `text`/`binary` content classification (`SPEC.md` §4.2.3).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum ContentClass {
    /// Valid UTF-8 prefix without NUL bytes (including empty files).
    Text,
    /// Prefix contains a NUL byte (`0x00`) or invalid UTF-8.
    Binary,
}

impl ContentClass {
    /// Returns the canonical lowercase string (`"text"` or `"binary"`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Binary => "binary",
        }
    }
}

impl fmt::Display for ContentClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Parses an optional `match-shebang:` modifier from a `trigger-policy-chain` YAML mapping.
pub(super) fn parse_optional_match_shebang(
    mapping: &serde_yaml::Mapping,
) -> Result<Option<Vec<String>>, PathPolicyEntryError> {
    let Some(val) = mapping.get(Value::String("match-shebang".to_string())) else {
        return Ok(None);
    };
    let raw = match val {
        Value::String(s) => vec![s.trim().to_string()],
        Value::Sequence(seq) => {
            if seq.is_empty() {
                return Err(PathPolicyEntryError::EmptyMatchShebang);
            }
            let mut out = Vec::with_capacity(seq.len());
            for item in seq {
                let Some(s) = item.as_str() else {
                    return Err(PathPolicyEntryError::InvalidMatchShebangType);
                };
                out.push(s.trim().to_string());
            }
            out
        }
        _ => return Err(PathPolicyEntryError::InvalidMatchShebangType),
    };
    validate_match_shebang_list(&raw)?;
    Ok(Some(raw))
}

/// Validates that every `match-shebang:` interpreter name is non-empty and a valid basename or `"*"`.
pub(super) fn validate_match_shebang_list(
    interpreters: &[String],
) -> Result<(), PathPolicyEntryError> {
    if interpreters.is_empty() {
        return Err(PathPolicyEntryError::EmptyMatchShebang);
    }
    for interp in interpreters {
        let trimmed = interp.trim();
        if trimmed.is_empty() {
            return Err(PathPolicyEntryError::EmptyMatchShebang);
        }
        if trimmed.contains('/') || trimmed.chars().any(char::is_whitespace) {
            return Err(PathPolicyEntryError::InvalidMatchShebangValue {
                value: trimmed.to_string(),
            });
        }
    }
    Ok(())
}

/// Parses an optional `content-class:` modifier (`text` | `binary`) from a YAML mapping.
pub(super) fn parse_optional_content_class(
    mapping: &serde_yaml::Mapping,
) -> Result<Option<ContentClass>, PathPolicyEntryError> {
    let Some(val) = mapping.get(Value::String("content-class".to_string())) else {
        return Ok(None);
    };
    let Some(s) = val.as_str() else {
        return Err(PathPolicyEntryError::InvalidContentClassType);
    };
    match s.trim() {
        "text" => Ok(Some(ContentClass::Text)),
        "binary" => Ok(Some(ContentClass::Binary)),
        other => Err(PathPolicyEntryError::InvalidContentClass {
            value: other.to_string(),
        }),
    }
}

/// Extracts the line-1 `#!` shebang interpreter basename from raw head bytes.
///
/// Returns `None` for binary/non-UTF-8 heads, files without `#!` at byte 0,
/// or empty shebang lines.
pub fn extract_shebang_from_bytes(bytes: &[u8]) -> Option<&str> {
    if is_binary_bytes(bytes) || !bytes.starts_with(b"#!") {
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
    extract_shebang_interpreter(first_line)
}

/// Returns `true` when `bytes` has a valid UTF-8 line-1 `#!` shebang matching any entry in `required`.
///
/// Matches `"*"` against any valid non-empty shebang interpreter, exact interpreter names,
/// and trailing ASCII version-suffix fallback (e.g., `python3.12` matches `"python"`).
pub fn matches_shebang_bytes(bytes: &[u8], required: &[String]) -> bool {
    let Some(interp) = extract_shebang_from_bytes(bytes) else {
        return false;
    };
    let base = interp.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    required.iter().any(|req| {
        let req = req.as_str();
        req == "*" || req == interp || (!base.is_empty() && base != interp && req == base)
    })
}

/// Returns `true` when `bytes` matches the requested [`ContentClass`] (`text` or `binary`).
pub fn matches_content_class_bytes(bytes: &[u8], class: ContentClass) -> bool {
    match class {
        ContentClass::Binary => is_binary_bytes(bytes),
        ContentClass::Text => !is_binary_bytes(bytes),
    }
}

/// Returns `true` when every interpreter requirement in `later` is subsumed by `earlier`.
///
/// Wildcard `"*"` subsumes any `match-shebang` set; otherwise every element of `later` must
/// appear in `earlier` (or match via version-suffix normalization, e.g., `"python"` subsumes `"python3"`).
pub fn shebang_set_subsumes(earlier: &[String], later: &[String]) -> bool {
    if earlier.iter().any(|e| e == "*") {
        return true;
    }
    if later.is_empty() || later.iter().any(|l| l == "*") {
        return false;
    }
    later.iter().all(|l| {
        let base = l.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
        earlier
            .iter()
            .any(|e| e == l || (!base.is_empty() && base != l && e == base))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_matches_shebang_bytes_exact_env_version_and_wildcard() {
        let py312 = b"#!/usr/bin/env -S FOO=1 python3.12 -u\nprint('hi')\n";
        assert!(matches_shebang_bytes(py312, &["python".to_string()]));
        assert!(matches_shebang_bytes(py312, &["python3.12".to_string()]));
        assert!(matches_shebang_bytes(py312, &["*".to_string()]));
        assert!(!matches_shebang_bytes(py312, &["bash".to_string()]));
        assert!(!matches_shebang_bytes(py312, &["python3".to_string()]));

        let py3 = b"#!/usr/bin/python3\nprint('hi')\n";
        assert!(matches_shebang_bytes(
            py3,
            &["python".to_string(), "python3".to_string()]
        ));
        assert!(matches_shebang_bytes(py3, &["python".to_string()]));

        // Line-2 shebang does not match
        let line2 = b"\n#!/usr/bin/env bash\necho hi\n";
        assert!(!matches_shebang_bytes(line2, &["*".to_string()]));

        // Binary head fails closed even if starting with #!
        let bin_shebang = b"#!/bin/sh\n\x00\x01\x02";
        assert!(!matches_shebang_bytes(bin_shebang, &["sh".to_string()]));
        assert!(!matches_shebang_bytes(bin_shebang, &["*".to_string()]));
    }

    #[test]
    fn test_matches_content_class_bytes() {
        assert!(matches_content_class_bytes(b"", ContentClass::Text));
        assert!(!matches_content_class_bytes(b"", ContentClass::Binary));

        assert!(matches_content_class_bytes(
            b"hello world\n",
            ContentClass::Text
        ));
        assert!(!matches_content_class_bytes(
            b"hello world\n",
            ContentClass::Binary
        ));

        assert!(matches_content_class_bytes(
            b"\x7fELF\x00\x01",
            ContentClass::Binary
        ));
        assert!(!matches_content_class_bytes(
            b"\x7fELF\x00\x01",
            ContentClass::Text
        ));

        // Invalid UTF-8 without NUL is binary
        assert!(matches_content_class_bytes(
            &[0xff, 0xfe, 0x41],
            ContentClass::Binary
        ));
        assert!(!matches_content_class_bytes(
            &[0xff, 0xfe, 0x41],
            ContentClass::Text
        ));
    }

    #[test]
    fn test_shebang_set_subsumes() {
        assert!(shebang_set_subsumes(
            &["*".to_string()],
            &["python".to_string()]
        ));
        assert!(!shebang_set_subsumes(
            &["python".to_string()],
            &["*".to_string()]
        ));
        assert!(shebang_set_subsumes(
            &["python".to_string()],
            &["python3".to_string()]
        ));
        assert!(shebang_set_subsumes(
            &["bash".to_string(), "sh".to_string()],
            &["bash".to_string()]
        ));
        assert!(!shebang_set_subsumes(
            &["bash".to_string()],
            &["bash".to_string(), "zsh".to_string()]
        ));
    }

    #[test]
    fn test_short_circuit_io_order_and_single_head_load() {
        use super::super::path_chain::{
            FileExhibitContentProvider, PathPolicyEntry, PolicyAction, compile_path_policy_entry,
            evaluate_path_policy_chain_with_exhibits, format_path_policy_chain,
            parse_path_policy_entry, parse_trigger_policy_entry,
        };

        struct CountingProvider<'a> {
            head: Option<&'a [u8]>,
            content: Option<&'a str>,
            head_calls: usize,
            content_calls: usize,
        }

        impl FileExhibitContentProvider for CountingProvider<'_> {
            fn load_raw_head(&mut self) -> Option<Vec<u8>> {
                self.head_calls += 1;
                self.head.map(<[u8]>::to_vec)
            }

            fn load_content(&mut self) -> Option<&str> {
                self.content_calls += 1;
                self.content
            }
        }

        let yaml: Value = serde_yaml::from_str(
            "allow: all\nmatch-shebang: [python, python3]\ncontent-class: text\n",
        )
        .expect("yaml");
        assert!(matches!(
            parse_path_policy_entry(&yaml),
            Err(PathPolicyEntryError::UnknownKey(k)) if k == "match-shebang" || k == "content-class"
        ));
        let parsed = parse_trigger_policy_entry(&yaml).expect("trigger entry");
        assert_eq!(
            format_path_policy_chain(&[parsed]),
            "allow all [match-shebang: python, python3] [content-class: text]"
        );

        let rules = vec![
            compile_path_policy_entry(
                &PathPolicyEntry::allow("scripts/*")
                    .with_match_shebang(vec!["python".to_string()])
                    .with_content_class(ContentClass::Text)
                    .with_match_str(vec!["import os".to_string()]),
            )
            .expect("rule 1"),
            compile_path_policy_entry(
                &PathPolicyEntry::deny("all").with_content_class(ContentClass::Binary),
            )
            .expect("rule 2"),
        ];

        // Path miss on rule 1 skips shebang/content, rule 2 checks content-class once (0 full content loads).
        let mut p_bin = CountingProvider {
            head: Some(b"\x7fELF\x00\x01"),
            content: None,
            head_calls: 0,
            content_calls: 0,
        };
        assert_eq!(
            evaluate_path_policy_chain_with_exhibits(&rules, "bin/app", &mut p_bin),
            Some(PolicyAction::Deny)
        );
        assert_eq!(p_bin.head_calls, 1);
        assert_eq!(p_bin.content_calls, 0);

        // Shebang miss on rule 1 short-circuits before content_matcher (0 full content loads),
        // and rule 2 reuses the cached raw head (still only 1 head load total).
        let mut p_sh = CountingProvider {
            head: Some(b"#!/usr/bin/env bash\necho hi\n"),
            content: Some("#!/usr/bin/env bash\necho hi\n"),
            head_calls: 0,
            content_calls: 0,
        };
        assert_eq!(
            evaluate_path_policy_chain_with_exhibits(&rules, "scripts/run", &mut p_sh),
            None
        );
        assert_eq!(p_sh.head_calls, 1);
        assert_eq!(p_sh.content_calls, 0);

        // Full match loads head once and content once.
        let mut p_py = CountingProvider {
            head: Some(b"#!/usr/bin/env python3.12\nimport os\n"),
            content: Some("#!/usr/bin/env python3.12\nimport os\n"),
            head_calls: 0,
            content_calls: 0,
        };
        assert_eq!(
            evaluate_path_policy_chain_with_exhibits(&rules, "scripts/run", &mut p_py),
            Some(PolicyAction::Allow)
        );
        assert_eq!(p_py.head_calls, 1);
        assert_eq!(p_py.content_calls, 1);
    }
}
