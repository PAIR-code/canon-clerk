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

//! Shared zero-match diagnostics for embedded `builtin:` canon policy selectors (`SPEC.md` §7.2).

use super::PolicyError;
use super::file_type::levenshtein;
use super::parse::invalid_policy;
use crate::builtin::{BuiltinCanon, builtin_canons};
use crate::discover::glob_matcher::GlobPattern;
use std::collections::BTreeSet;

const VALID_CANON_SELECTOR_PREFIXES: &[&str] = &["builtin", "parents"];

pub(crate) fn unknown_selector_prefix_error(
    path: &str,
    chain_key: &str,
    idx: usize,
    selector: &str,
    prefix: &str,
) -> PolicyError {
    let suggestion = suggest_canon_selector_prefix(prefix)
        .map(|s| format!(" Did you mean `{s}:`?"))
        .unwrap_or_default();
    invalid_policy(
        path,
        format!(
            "`{chain_key}[{idx}]` selector `{selector}` uses unrecognized realm prefix `{prefix}:`.{suggestion} Valid prefixes are `builtin:` and `parents:` (`inline:` canons are CLI-only; omit the prefix for local `.canons/` paths)."
        ),
    )
}

fn suggest_canon_selector_prefix(unknown: &str) -> Option<&'static str> {
    let trimmed = unknown.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    closest_match(&lower, VALID_CANON_SELECTOR_PREFIXES.iter().copied(), 2)
}

/// A non-fatal diagnostic for a `canon-policy-chain:` selector that matches zero embedded canons.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnmatchedBuiltinSelectorDiagnostic {
    /// Workspace-relative POSIX path of the policy file containing the selector.
    pub policy_path: String,
    /// 0-based index of the rule in `canon-policy-chain:`.
    pub rule_index: usize,
    /// Normalized selector string (e.g., `builtin:api-desgin/**`).
    pub selector: String,
    /// Actionable human-readable warning message with remediation hints.
    pub message: String,
}

pub(crate) fn has_glob_meta(pattern: &str) -> bool {
    pattern.contains(['*', '?', '[', '{'])
}

/// Checks whether a `builtin:` selector glob matches at least one canon in the compile-time
/// embedded `builtin:` registry. Returns an actionable warning message when it matches zero canons.
pub(crate) fn diagnose_unmatched_builtin_glob(glob: &GlobPattern) -> Option<String> {
    diagnose_unmatched_builtin_glob_in(glob, builtin_canons())
}

fn diagnose_unmatched_builtin_glob_in(
    glob: &GlobPattern,
    canons: &[BuiltinCanon],
) -> Option<String> {
    let matches_any = canons.iter().any(|entry| {
        let diag_path = entry
            .source_ref
            .strip_prefix("builtin:")
            .unwrap_or(entry.source_ref);
        glob.is_match(diag_path)
    });
    if matches_any {
        return None;
    }

    let pattern = glob.as_str();
    if pattern == "*" {
        return Some(
            "Selector 'builtin:*' in 'canon-policy-chain' matches zero embedded canons because single '*' does not cross '/' in '<domain>/<stem>' paths. Use 'builtin:**' (or 'builtin:*/*') to match all embedded canons."
                .to_string(),
        );
    }

    let domains: BTreeSet<&str> = canons.iter().map(|entry| entry.domain).collect();
    let domains_csv = domains.iter().copied().collect::<Vec<_>>().join(", ");

    let Some((domain_part, rest_part)) = pattern.split_once('/') else {
        return Some(format!(
            "Selector 'builtin:{pattern}' in 'canon-policy-chain' matches zero embedded canons. Available builtin domains: {domains_csv}."
        ));
    };

    if has_glob_meta(domain_part) {
        return Some(format!(
            "Selector 'builtin:{pattern}' in 'canon-policy-chain' matches zero embedded canons. Available builtin domains: {domains_csv}."
        ));
    }

    if !domains.contains(domain_part) {
        let lower_domain = domain_part.to_ascii_lowercase();
        let max_dist = (lower_domain.len() / 3).clamp(2, 3);
        let suggestion = closest_match(&lower_domain, domains.iter().copied(), max_dist)
            .map(|best| {
                format!(" Did you mean domain '{best}' (e.g., 'builtin:{best}/{rest_part}')?")
            })
            .unwrap_or_default();
        return Some(format!(
            "Selector 'builtin:{pattern}' in 'canon-policy-chain' matches zero embedded canons: unknown builtin domain '{domain_part}'.{suggestion} Available builtin domains: {domains_csv}."
        ));
    }

    if rest_part.is_empty() {
        return Some(format!(
            "Selector 'builtin:{pattern}' in 'canon-policy-chain' matches zero embedded canons (trailing '/' matches no '<domain>/<stem>' path). Use 'builtin:{domain_part}/**' (or 'builtin:{domain_part}/*')."
        ));
    }

    if !has_glob_meta(rest_part) {
        let lower_stem = rest_part.to_ascii_lowercase();
        let max_dist = (lower_stem.len() / 3).clamp(2, 6);
        let domain_stems = canons
            .iter()
            .filter(|entry| entry.domain == domain_part)
            .map(|entry| entry.stem);
        if let Some(best_stem) = closest_match(&lower_stem, domain_stems, max_dist) {
            return Some(format!(
                "Selector 'builtin:{pattern}' in 'canon-policy-chain' matches zero embedded canons in domain '{domain_part}'. Did you mean 'builtin:{domain_part}/{best_stem}'?"
            ));
        }
        return Some(format!(
            "Selector 'builtin:{pattern}' in 'canon-policy-chain' matches zero embedded canons in domain '{domain_part}'. Verify the canon stem or use 'builtin:{domain_part}/**' to target the entire domain."
        ));
    }

    Some(format!(
        "Selector 'builtin:{pattern}' in 'canon-policy-chain' matches zero embedded canons in domain '{domain_part}'. Verify the pattern against embedded 'builtin:{domain_part}/*' canons."
    ))
}

fn closest_match<'a>(
    query_lower: &str,
    candidates: impl IntoIterator<Item = &'a str>,
    max_dist: usize,
) -> Option<&'a str> {
    let mut best: Option<(&'a str, usize)> = None;
    for candidate in candidates {
        let dist = levenshtein(query_lower, candidate);
        if dist <= max_dist && best.is_none_or(|(_, best_d)| dist < best_d) {
            best = Some((candidate, dist));
        }
    }
    best.map(|(candidate, _)| candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_CANONS: &[BuiltinCanon] = &[
        BuiltinCanon {
            source_ref: "builtin:api-design/public-apis-must-be-versioned",
            domain: "api-design",
            stem: "public-apis-must-be-versioned",
            raw_markdown: "",
        },
        BuiltinCanon {
            source_ref: "builtin:cli/boolean-cli-flags-must-use-positive-polarity",
            domain: "cli",
            stem: "boolean-cli-flags-must-use-positive-polarity",
            raw_markdown: "",
        },
    ];

    #[test]
    fn test_matched_builtin_selector_returns_none() {
        for pat in [
            "**",
            "cli/**",
            "cli/*",
            "cli/boolean-cli-flags-must-use-positive-polarity",
        ] {
            let glob = GlobPattern::parse(pat).unwrap();
            assert!(
                diagnose_unmatched_builtin_glob_in(&glob, SAMPLE_CANONS).is_none(),
                "expected `{pat}` to match"
            );
        }
    }

    #[test]
    fn test_single_star_suggests_double_star() {
        let glob = GlobPattern::parse("*").unwrap();
        let msg =
            diagnose_unmatched_builtin_glob_in(&glob, SAMPLE_CANONS).expect("builtin:* must warn");
        assert!(msg.contains("builtin:**"), "msg: {msg}");
    }

    #[test]
    fn test_domain_typo_suggests_closest_and_lists_domains() {
        let glob = GlobPattern::parse("api-desgin/**").unwrap();
        let msg = diagnose_unmatched_builtin_glob_in(&glob, SAMPLE_CANONS)
            .expect("domain typo must warn");
        assert!(
            msg.contains("Did you mean domain 'api-design'"),
            "msg: {msg}"
        );
        assert!(msg.contains("api-design, cli"), "msg: {msg}");
    }

    #[test]
    fn test_stem_typo_suggests_closest_stem() {
        let glob = GlobPattern::parse("cli/boolean-cli-flags-must-use-positive-polarty").unwrap();
        let msg =
            diagnose_unmatched_builtin_glob_in(&glob, SAMPLE_CANONS).expect("stem typo must warn");
        assert!(
            msg.contains("Did you mean 'builtin:cli/boolean-cli-flags-must-use-positive-polarity'"),
            "msg: {msg}"
        );
    }

    #[test]
    fn test_unrelated_stem_omits_bogus_suggestion() {
        let glob = GlobPattern::parse("cli/nonexistent-rule").unwrap();
        let msg = diagnose_unmatched_builtin_glob_in(&glob, SAMPLE_CANONS)
            .expect("nonexistent stem must warn");
        assert!(!msg.contains("Did you mean"), "msg: {msg}");
        assert!(msg.contains("builtin:cli/**"), "msg: {msg}");
    }

    #[test]
    fn test_trailing_slash_suggests_glob() {
        let glob = GlobPattern::parse("cli/").unwrap();
        let msg = diagnose_unmatched_builtin_glob_in(&glob, SAMPLE_CANONS)
            .expect("trailing slash must warn");
        assert!(msg.contains("builtin:cli/**"), "msg: {msg}");
    }
}
