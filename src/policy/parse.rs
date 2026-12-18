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

//! Fail-fast YAML schema parser and validator for `<scope>/.canons/policy-chains.yaml` (`SPEC.md` §7.2).

use super::selector_diagnostics::{UnknownPrefixContext, has_glob_meta};
use super::survey::{SURVEY_CONTEXT_CHAIN_KEY, parse_survey_context_chain};
use super::{
    CompiledCanonPolicyRule, CompiledPolicyFile, PolicyAction, PolicyCanonSelector, PolicyError,
};
use crate::canon::CANON_FILE_EXT;
use crate::discover::glob_matcher::GlobPattern;
use serde_yaml::Value;

const CANON_POLICY_CHAIN_KEY: &str = "canon-policy-chain";

const RUNTIME_ISOLATION_KEYS: &[&str] = &[
    "providers",
    "defaults",
    "nodes",
    "apiKey",
    "api_key",
    "gemini_api_key",
    "typesafe_api_key",
    "baseUrl",
    "base_url",
    "model",
    "models",
    "credentials",
    "thinking_level",
    "reasoning_budget",
    "diff_head_lines",
    "diffHeadLines",
    "max_file_chars",
    "maxFileChars",
    "max_total_chars",
    "maxTotalChars",
];

const DEFERRED_TOP_LEVEL_KEYS: &[&str] = &["validate", "packs"];

pub(crate) fn parse_policy_file(
    path: &str,
    raw_yaml: &str,
) -> Result<CompiledPolicyFile, PolicyError> {
    if raw_yaml.trim().is_empty() {
        return Ok(CompiledPolicyFile::default());
    }

    let value: Value = serde_yaml::from_str(raw_yaml)
        .map_err(|err| invalid_policy(path, format!("Malformed YAML: {err}")))?;

    if value.is_null() {
        return Ok(CompiledPolicyFile::default());
    }

    let Some(root) = value.as_mapping() else {
        return Err(invalid_policy(
            path,
            "Root YAML document must be a mapping (e.g., `canon-policy-chain: [...]` or `survey-context-chain: [...]`).",
        ));
    };

    for key in root.keys() {
        let Some(key_str) = key.as_str() else {
            return Err(invalid_policy(
                path,
                "Top-level keys in `.canons/policy-chains.yaml` must be strings.",
            ));
        };
        if !matches!(key_str, CANON_POLICY_CHAIN_KEY | SURVEY_CONTEXT_CHAIN_KEY) {
            return Err(unknown_key_error(path, key_str, "top-level"));
        }
    }

    let canon_policy_chain = match root.get(Value::String(CANON_POLICY_CHAIN_KEY.to_string())) {
        None => Vec::new(),
        Some(rules_val) if rules_val.is_null() => Vec::new(),
        Some(rules_val) => {
            let Some(rules_seq) = rules_val.as_sequence() else {
                return Err(invalid_policy(
                    path,
                    "`canon-policy-chain` must be a YAML sequence of policy entry mappings.",
                ));
            };
            let mut rules = Vec::with_capacity(rules_seq.len());
            for (idx, item) in rules_seq.iter().enumerate() {
                rules.push(parse_canon_policy_rule(path, idx, item)?);
            }
            rules
        }
    };

    let survey_context_chain = parse_survey_context_chain(
        path,
        root.get(Value::String(SURVEY_CONTEXT_CHAIN_KEY.to_string())),
    )?;

    Ok(CompiledPolicyFile {
        canon_policy_chain,
        survey_context_chain,
    })
}

fn parse_canon_policy_rule(
    path: &str,
    idx: usize,
    item: &Value,
) -> Result<CompiledCanonPolicyRule, PolicyError> {
    let Some(mapping) = item.as_mapping() else {
        return Err(invalid_policy(
            path,
            format!(
                "`{CANON_POLICY_CHAIN_KEY}[{idx}]` must be a YAML mapping specifying `allow` or `deny`."
            ),
        ));
    };

    for key in mapping.keys() {
        let Some(key_str) = key.as_str() else {
            return Err(invalid_policy(
                path,
                format!("`{CANON_POLICY_CHAIN_KEY}[{idx}]` keys must be strings."),
            ));
        };
        if !matches!(key_str, "allow" | "deny" | "exhibits") {
            return Err(unknown_key_error(
                path,
                key_str,
                &format!("`{CANON_POLICY_CHAIN_KEY}[{idx}]`"),
            ));
        }
    }

    let allow_val = mapping.get(Value::String("allow".to_string()));
    let deny_val = mapping.get(Value::String("deny".to_string()));

    let (action, selector_val) = match (allow_val, deny_val) {
        (Some(v), None) => (PolicyAction::Allow, v),
        (None, Some(v)) => (PolicyAction::Deny, v),
        (Some(_), Some(_)) => {
            return Err(invalid_policy(
                path,
                format!(
                    "`{CANON_POLICY_CHAIN_KEY}[{idx}]` cannot specify both `allow` and `deny`."
                ),
            ));
        }
        (None, None) => {
            return Err(invalid_policy(
                path,
                format!("`{CANON_POLICY_CHAIN_KEY}[{idx}]` must specify either `allow` or `deny`."),
            ));
        }
    };

    let Some(selector_str) = selector_val.as_str() else {
        return Err(invalid_policy(
            path,
            format!(
                "`{CANON_POLICY_CHAIN_KEY}[{idx}]` action selector must be a non-empty string."
            ),
        ));
    };
    let selector = parse_canon_selector(path, idx, selector_str)?;
    if action == PolicyAction::Allow && selector == PolicyCanonSelector::All {
        return Err(invalid_policy(
            path,
            format!(
                "`{CANON_POLICY_CHAIN_KEY}[{idx}]` forbids `allow: all` because the `extended:` realm contains opt-in and potentially mutually incompatible rule packs (`SPEC.md` §7.2). Use `- allow: default` for default-on realms (`local` + `builtin:`) plus explicit `- allow: \"extended:<pack>/**\"` entries for opt-in packs."
            ),
        ));
    }

    let exhibits = match mapping.get(Value::String("exhibits".to_string())) {
        None => None,
        Some(ex_val) => Some(parse_exhibits(path, idx, ex_val)?),
    };

    Ok(CompiledCanonPolicyRule {
        action,
        selector,
        exhibits,
    })
}

fn parse_canon_selector(
    path: &str,
    idx: usize,
    raw: &str,
) -> Result<PolicyCanonSelector, PolicyError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(invalid_policy(
            path,
            format!("`{CANON_POLICY_CHAIN_KEY}[{idx}]` canon selector must not be empty."),
        ));
    }

    if trimmed == "all" {
        return Ok(PolicyCanonSelector::All);
    }

    if trimmed == "default" {
        return Ok(PolicyCanonSelector::Default);
    }

    if let Some(rest) = trimmed.strip_prefix("builtin:") {
        let glob = parse_selector_glob(SelectorGlobInput {
            path,
            rule_index: idx,
            realm: SelectorRealm::Builtin,
            raw_pattern: rest,
        })?;
        return Ok(PolicyCanonSelector::Builtin(glob));
    }

    if let Some(rest) = trimmed.strip_prefix("extended:") {
        let glob = parse_selector_glob(SelectorGlobInput {
            path,
            rule_index: idx,
            realm: SelectorRealm::Extended,
            raw_pattern: rest,
        })?;
        return Ok(PolicyCanonSelector::Extended(glob));
    }

    if let Some(rest) = trimmed.strip_prefix("parents:") {
        let glob = parse_selector_glob(SelectorGlobInput {
            path,
            rule_index: idx,
            realm: SelectorRealm::Parents,
            raw_pattern: rest,
        })?;
        return Ok(PolicyCanonSelector::Parents(glob));
    }

    if trimmed.starts_with("tag:") || trimmed.starts_with("inspect:") {
        return Err(invalid_policy(
            path,
            format!(
                "`{CANON_POLICY_CHAIN_KEY}[{idx}]` selector `{trimmed}` uses a deferred v1 prefix (`tag:`/`inspect:` are not supported in v1)."
            ),
        ));
    }

    if trimmed.starts_with("inline:") {
        return Err(invalid_policy(
            path,
            format!(
                "`{CANON_POLICY_CHAIN_KEY}[{idx}]` selector `{trimmed}` uses `inline:`, which is CLI-only (`--canon-name`/`--canon-body`) and cannot be referenced in `.canons/policy-chains.yaml`. Valid prefixes are `builtin:`, `extended:`, and `parents:` (or omit the prefix for local `.canons/` paths)."
            ),
        ));
    }

    if let Some((prefix, _rest)) = trimmed.split_once(':')
        && !prefix.contains('/')
        && !prefix.contains('\\')
    {
        return Err(UnknownPrefixContext {
            path,
            rule_index: idx,
            selector: trimmed,
            prefix,
        }
        .into_policy_error());
    }

    let glob = parse_selector_glob(SelectorGlobInput {
        path,
        rule_index: idx,
        realm: SelectorRealm::Local,
        raw_pattern: trimmed,
    })?;
    Ok(PolicyCanonSelector::Local(glob))
}

#[derive(Clone, Copy)]
enum SelectorRealm {
    Builtin,
    Extended,
    Parents,
    Local,
}

impl SelectorRealm {
    fn prefix(self) -> &'static str {
        match self {
            Self::Builtin => "builtin:",
            Self::Extended => "extended:",
            Self::Parents => "parents:",
            Self::Local => "",
        }
    }

    fn requires_domain_slash(self) -> bool {
        matches!(self, Self::Builtin | Self::Extended)
    }
}

struct SelectorGlobInput<'a> {
    path: &'a str,
    rule_index: usize,
    realm: SelectorRealm,
    raw_pattern: &'a str,
}

fn parse_selector_glob(input: SelectorGlobInput<'_>) -> Result<GlobPattern, PolicyError> {
    let prefix = input.realm.prefix();
    let idx = input.rule_index;
    let raw_pattern = input.raw_pattern;
    let trimmed = raw_pattern.trim();
    if trimmed.is_empty() {
        return Err(invalid_policy(
            input.path,
            format!(
                "`{CANON_POLICY_CHAIN_KEY}[{idx}]` selector `{prefix}{raw_pattern}` must not be empty."
            ),
        ));
    }
    validate_no_traversal_or_absolute(
        input.path,
        &format!("`{CANON_POLICY_CHAIN_KEY}[{idx}]` selector"),
        trimmed,
    )?;

    let stripped = strip_trailing_canon_ext(trimmed);
    if stripped.trim().is_empty() {
        return Err(invalid_policy(
            input.path,
            format!(
                "`{CANON_POLICY_CHAIN_KEY}[{idx}]` selector `{prefix}{raw_pattern}` is empty after extension normalization."
            ),
        ));
    }

    if input.realm.requires_domain_slash()
        && !has_glob_meta(stripped)
        && !stripped.contains('/')
        && !stripped.contains('\\')
    {
        return Err(invalid_policy(
            input.path,
            format!(
                "`{CANON_POLICY_CHAIN_KEY}[{idx}]` selector `{prefix}{raw_pattern}` specifies a bare domain without `/` or glob wildcards and would match zero embedded canons (embedded canons use `<domain>/<stem>` paths). Use `{prefix}{stripped}/**` (or `{prefix}{stripped}/*`) instead."
            ),
        ));
    }

    GlobPattern::parse(stripped).map_err(|err| {
        invalid_policy(
            input.path,
            format!("`{CANON_POLICY_CHAIN_KEY}[{idx}]` selector `{prefix}{raw_pattern}`: {err}"),
        )
    })
}

fn parse_exhibits(path: &str, idx: usize, value: &Value) -> Result<Vec<GlobPattern>, PolicyError> {
    let raw_items: Vec<&str> = match value {
        Value::String(s) => vec![s.as_str()],
        Value::Sequence(seq) => {
            let mut items = Vec::with_capacity(seq.len());
            for (item_idx, elem) in seq.iter().enumerate() {
                let Some(s) = elem.as_str() else {
                    return Err(invalid_policy(
                        path,
                        format!(
                            "`{CANON_POLICY_CHAIN_KEY}[{idx}].exhibits[{item_idx}]` must be a glob string."
                        ),
                    ));
                };
                items.push(s);
            }
            items
        }
        _ => {
            return Err(invalid_policy(
                path,
                format!(
                    "`{CANON_POLICY_CHAIN_KEY}[{idx}].exhibits` must be a glob string or list of glob strings."
                ),
            ));
        }
    };

    let mut globs = Vec::with_capacity(raw_items.len());
    for raw in raw_items {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(invalid_policy(
                path,
                format!(
                    "`{CANON_POLICY_CHAIN_KEY}[{idx}].exhibits` contains an empty glob pattern."
                ),
            ));
        }
        if trimmed.starts_with("plane=") {
            return Err(invalid_policy(
                path,
                format!(
                    "`{CANON_POLICY_CHAIN_KEY}[{idx}].exhibits` entry `{trimmed}` uses a deferred fielded exhibit query (not supported in v1)."
                ),
            ));
        }
        validate_no_traversal_or_absolute(
            path,
            &format!("`{CANON_POLICY_CHAIN_KEY}[{idx}].exhibits`"),
            trimmed,
        )?;
        let glob = GlobPattern::parse(trimmed).map_err(|err| {
            invalid_policy(
                path,
                format!("`{CANON_POLICY_CHAIN_KEY}[{idx}].exhibits` pattern `{raw}`: {err}"),
            )
        })?;
        globs.push(glob);
    }

    Ok(globs)
}

/// Validates that `raw_pattern` is scope-relative (no leading `/` and no `..` traversal segments).
///
/// # Errors
///
/// Returns [`PolicyError::InvalidPolicyFile`] when `raw_pattern` begins with `/` or contains
/// `..` directory traversal segments.
pub(super) fn validate_no_traversal_or_absolute(
    path: &str,
    context: &str,
    raw_pattern: &str,
) -> Result<(), PolicyError> {
    let posix = raw_pattern.replace('\\', "/");
    if posix.starts_with('/') {
        return Err(invalid_policy(
            path,
            format!(
                "{context} `{raw_pattern}` must be relative to its enclosing scope (leading `/` is forbidden)."
            ),
        ));
    }
    if posix.split('/').any(|seg| seg == "..") {
        return Err(invalid_policy(
            path,
            format!("{context} `{raw_pattern}` must not contain directory traversal (`../`)."),
        ));
    }
    Ok(())
}

fn strip_trailing_canon_ext(pattern: &str) -> &str {
    if pattern.len() >= CANON_FILE_EXT.len()
        && pattern[pattern.len() - CANON_FILE_EXT.len()..].eq_ignore_ascii_case(CANON_FILE_EXT)
    {
        &pattern[..pattern.len() - CANON_FILE_EXT.len()]
    } else {
        pattern
    }
}

pub(super) fn unknown_key_error(path: &str, key: &str, location: &str) -> PolicyError {
    if RUNTIME_ISOLATION_KEYS.contains(&key) {
        invalid_policy(
            path,
            format!(
                "Forbidden clerk runtime/credential/budget key `{key}` in {location}. \
                 Runtime provider bindings, API keys, and budgets must reside outside the workspace \
                 in `~/.config/canon-clerk/config.json`, environment variables, or CLI flags."
            ),
        )
    } else if DEFERRED_TOP_LEVEL_KEYS.contains(&key) {
        invalid_policy(
            path,
            format!(
                "Unsupported {location} key `{key}` (`{key}:` is deferred beyond v1 and cannot be used in `.canons/policy-chains.yaml`)."
            ),
        )
    } else {
        invalid_policy(
            path,
            format!("Unrecognized {location} key `{key}` in `.canons/policy-chains.yaml`."),
        )
    }
}

pub(super) fn invalid_policy(path: &str, message: impl Into<String>) -> PolicyError {
    PolicyError::InvalidPolicyFile {
        path: path.to_string(),
        message: message.into(),
    }
}
