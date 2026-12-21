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

//! `survey-context-chain:` fail-fast YAML parser backed by the shared path policy engine (`SPEC.md` §7.2).

use super::PolicyError;
use super::parse::{invalid_policy, unknown_key_error};
use super::path_chain::{
    CompiledPathPolicyRule, PathPolicyEntryError, parse_and_compile_path_policy_entry,
};
use serde_yaml::Value;

pub(super) const SURVEY_CONTEXT_CHAIN_KEY: &str = "survey-context-chain";

/// Built-in repository-root default allowlist for `survey-context-chain:` fall-through (`SPEC.md` §7.2).
pub const DEFAULT_SURVEY_CONTEXT_PATHS: &[&str] = &[
    "README.md",
    "README.txt",
    "README",
    "llms.txt",
    "Cargo.toml",
    "package.json",
    "pyproject.toml",
    "go.mod",
];

pub(super) fn parse_survey_context_chain(
    path: &str,
    rules_val: Option<&Value>,
) -> Result<Vec<CompiledPathPolicyRule>, PolicyError> {
    let Some(val) = rules_val else {
        return Ok(Vec::new());
    };
    if val.is_null() {
        return Ok(Vec::new());
    }
    let Some(rules_seq) = val.as_sequence() else {
        return Err(invalid_policy(
            path,
            "`survey-context-chain` must be a YAML sequence of policy entry mappings.",
        ));
    };

    let mut rules = Vec::with_capacity(rules_seq.len());
    for (idx, item) in rules_seq.iter().enumerate() {
        rules.push(parse_survey_context_rule(path, idx, item)?);
    }
    Ok(rules)
}

fn parse_survey_context_rule(
    path: &str,
    idx: usize,
    item: &Value,
) -> Result<CompiledPathPolicyRule, PolicyError> {
    parse_and_compile_path_policy_entry(item).map_err(|err| match err {
        PathPolicyEntryError::NotMapping => invalid_policy(
            path,
            format!(
                "`{SURVEY_CONTEXT_CHAIN_KEY}[{idx}]` must be a YAML mapping specifying `allow` or `deny`."
            ),
        ),
        PathPolicyEntryError::NonStringKey => invalid_policy(
            path,
            format!("`{SURVEY_CONTEXT_CHAIN_KEY}[{idx}]` keys must be strings."),
        ),
        PathPolicyEntryError::UnknownKey(key) => {
            unknown_key_error(path, &key, &format!("`{SURVEY_CONTEXT_CHAIN_KEY}[{idx}]`"))
        }
        PathPolicyEntryError::BothAllowAndDeny => invalid_policy(
            path,
            format!(
                "`{SURVEY_CONTEXT_CHAIN_KEY}[{idx}]` cannot specify both `allow` and `deny`."
            ),
        ),
        PathPolicyEntryError::MissingAction => invalid_policy(
            path,
            format!(
                "`{SURVEY_CONTEXT_CHAIN_KEY}[{idx}]` must specify either `allow` or `deny`."
            ),
        ),
        PathPolicyEntryError::NonStringPattern => invalid_policy(
            path,
            format!(
                "`{SURVEY_CONTEXT_CHAIN_KEY}[{idx}]` action selector must be a non-empty string."
            ),
        ),
        PathPolicyEntryError::EmptyPattern => invalid_policy(
            path,
            format!("`{SURVEY_CONTEXT_CHAIN_KEY}[{idx}]` path selector must not be empty."),
        ),
        PathPolicyEntryError::LeadingSlash(pattern) => invalid_policy(
            path,
            format!(
                "`{SURVEY_CONTEXT_CHAIN_KEY}[{idx}]` selector `{pattern}` must be relative to its enclosing scope (leading `/` is forbidden)."
            ),
        ),
        PathPolicyEntryError::DirectoryTraversal(pattern) => invalid_policy(
            path,
            format!(
                "`{SURVEY_CONTEXT_CHAIN_KEY}[{idx}]` selector `{pattern}` must not contain directory traversal (`../`)."
            ),
        ),
        PathPolicyEntryError::MisplacedModifierPrefix { pattern, .. } => invalid_policy(
            path,
            format!(
                "`{SURVEY_CONTEXT_CHAIN_KEY}[{idx}]` selector `{pattern}` embeds a modifier prefix, but `{SURVEY_CONTEXT_CHAIN_KEY}` accepts path globs or `all` only and does not support modifier keys."
            ),
        ),
        PathPolicyEntryError::InvalidGlob { pattern, message } => invalid_policy(
            path,
            format!(
                "`{SURVEY_CONTEXT_CHAIN_KEY}[{idx}]` selector `{pattern}`: Invalid glob pattern `{pattern}`: {message}"
            ),
        ),
        PathPolicyEntryError::InvalidFileTypeType
        | PathPolicyEntryError::EmptyFileType
        | PathPolicyEntryError::UnknownFileType { .. }
        | PathPolicyEntryError::InvalidMatchShebangType
        | PathPolicyEntryError::EmptyMatchShebang
        | PathPolicyEntryError::InvalidMatchShebangValue { .. }
        | PathPolicyEntryError::InvalidContentClassType
        | PathPolicyEntryError::InvalidContentClass { .. }
        | PathPolicyEntryError::BothMatchStrAndMatchRegex
        | PathPolicyEntryError::InvalidContentMatcherType { .. }
        | PathPolicyEntryError::EmptyContentMatcher { .. }
        | PathPolicyEntryError::InvalidRegex { .. }
        | PathPolicyEntryError::InvalidSemanticClassValue
        | PathPolicyEntryError::EmptySemanticClass
        | PathPolicyEntryError::UnknownSemanticClass { .. }
        | PathPolicyEntryError::UnsatisfiableBinarySemanticClass
        | PathPolicyEntryError::SemanticClassForbiddenInFileTypes => invalid_policy(
            path,
            format!(
                "`{SURVEY_CONTEXT_CHAIN_KEY}[{idx}]` does not support `file-type`, `match-shebang`, `content-class`, `semantic-class`, or content-matching riders (`match-str` / `match-regex`)."
            ),
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_misplaced_modifier_prefix_without_suggesting_sibling_modifiers() {
        let yaml: Value = serde_yaml::from_str("- allow: \"file-type:rust\"\n").expect("yaml");
        let err = parse_survey_context_chain(".canons/policy-chains.yaml", Some(&yaml))
            .expect_err("must reject misplaced modifier prefix");
        let msg = err.to_string();
        assert!(
            msg.contains("accepts path globs or `all` only and does not support modifier keys"),
            "unexpected error: {msg}"
        );
        assert!(
            !msg.contains("sibling"),
            "must not suggest sibling modifiers in survey-context-chain: {msg}"
        );
    }
}
