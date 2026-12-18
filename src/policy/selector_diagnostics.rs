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

use super::file_type::levenshtein;
use super::parse::invalid_policy;
use super::{CompiledPolicyFile, POLICY_CHAINS_FILENAME, PolicyCanonSelector, PolicyError};
use crate::builtin::builtin_canons;
use crate::discover::glob_matcher::GlobPattern;
use std::collections::{BTreeMap, BTreeSet};

const CANON_POLICY_CHAIN_KEY: &str = "canon-policy-chain";
const VALID_CANON_SELECTOR_PREFIXES: &[&str] = &["builtin", "parents"];

/// Structured context for reporting an unrecognized `<prefix>:` selector realm in `canon-policy-chain:`.
pub(crate) struct UnknownPrefixContext<'a> {
    pub(crate) path: &'a str,
    pub(crate) rule_index: usize,
    pub(crate) selector: &'a str,
    pub(crate) prefix: &'a str,
}

impl UnknownPrefixContext<'_> {
    pub(crate) fn into_policy_error(self) -> PolicyError {
        let suggestion = suggest_canon_selector_prefix(self.prefix)
            .map(|s| format!(" Did you mean `{s}:`?"))
            .unwrap_or_default();
        invalid_policy(
            self.path,
            format!(
                "`{CANON_POLICY_CHAIN_KEY}[{}]` selector `{}` uses unrecognized realm prefix `{}:`.{suggestion} Valid prefixes are `builtin:` and `parents:` (`inline:` canons are CLI-only; omit the prefix for local `.canons/` paths).",
                self.rule_index, self.selector, self.prefix,
            ),
        )
    }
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

pub(super) fn collect_unmatched_builtin_selectors(
    files_by_scope: &BTreeMap<Option<String>, CompiledPolicyFile>,
) -> Vec<UnmatchedBuiltinSelectorDiagnostic> {
    let mut diagnostics = Vec::new();
    for (scope, compiled) in files_by_scope {
        let policy_path = match scope {
            None => format!(".canons/{POLICY_CHAINS_FILENAME}"),
            Some(dir) => format!("{dir}/.canons/{POLICY_CHAINS_FILENAME}"),
        };
        for (rule_index, rule) in compiled.canon_policy_chain.iter().enumerate() {
            if let PolicyCanonSelector::Builtin(glob) = &rule.selector
                && let Some(message) = diagnose_unmatched_builtin_glob(glob)
            {
                diagnostics.push(UnmatchedBuiltinSelectorDiagnostic {
                    policy_path: policy_path.clone(),
                    rule_index,
                    selector: format!("builtin:{}", glob.as_str()),
                    message,
                });
            }
        }
    }
    diagnostics.sort_by(|a, b| {
        a.policy_path
            .cmp(&b.policy_path)
            .then(a.rule_index.cmp(&b.rule_index))
    });
    diagnostics
}

/// Checks whether a `builtin:` selector glob matches at least one canon in the compile-time
/// embedded `builtin:` registry.
///
/// Returns `None` when at least one embedded canon matches the glob, or `Some(message)` containing
/// actionable remediation when zero embedded canons match.
pub(crate) fn diagnose_unmatched_builtin_glob(glob: &GlobPattern) -> Option<String> {
    let canons = builtin_canons();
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
