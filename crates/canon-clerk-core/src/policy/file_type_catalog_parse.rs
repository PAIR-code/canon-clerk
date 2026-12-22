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

//! YAML parsing, cycle detection, chain-inferred subsumption, and extension indexing
//! helpers for [`FileTypeCatalog`].

use super::file_type_catalog::{FileTypeCatalog, FileTypeCatalogError, ScopedFileTypeChain};
use super::path_chain::{
    CompiledPathPolicyRule, PathPolicyEntryError, PathPolicySelector, PolicyAction,
    parse_and_compile_catalog_entry,
};
use serde_yaml::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VisitState {
    Visiting,
    Visited,
}

pub(super) fn format_invalid_rule_error(
    f: &mut fmt::Formatter<'_>,
    slug: &str,
    index: usize,
    error: &PathPolicyEntryError,
) -> fmt::Result {
    match error {
        PathPolicyEntryError::MisplacedModifierPrefix {
            action,
            pattern,
            modifier,
            value,
        } => {
            if *modifier == "semantic-class" {
                write!(
                    f,
                    "invalid rule #{index} in file-type `{slug}`: selector `{pattern}` embeds a `semantic-class:` modifier prefix, which is forbidden in `file-types.yaml` catalogs (see SPEC.md §4.2.3); use a path glob or `all` with deterministic modifiers only"
                )
            } else {
                let example_val = if value.is_empty() {
                    "<value>"
                } else {
                    value.as_str()
                };
                let action_str = action.as_str();
                write!(
                    f,
                    "invalid rule #{index} in file-type `{slug}`: selector `{pattern}` embeds a modifier prefix inside `{action_str}:`; use `{action_str}: all` with sibling `{modifier}: {example_val}` instead (see SPEC.md §4.2.3)"
                )
            }
        }
        other => write!(f, "invalid rule #{index} in file-type `{slug}`: {other:?}"),
    }
}

pub(super) fn parse_file_type_chains(
    root: &serde_yaml::Mapping,
    require_section: bool,
) -> Result<BTreeMap<String, Vec<CompiledPathPolicyRule>>, FileTypeCatalogError> {
    let Some(ft_val) = root.get(Value::String("file-types".to_string())) else {
        if require_section {
            return Err(FileTypeCatalogError::InvalidSchema(
                "missing required top-level `file-types` mapping".to_string(),
            ));
        }
        return Ok(BTreeMap::new());
    };
    if ft_val.is_null() && !require_section {
        return Ok(BTreeMap::new());
    }
    let Some(ft_map) = ft_val.as_mapping() else {
        return Err(FileTypeCatalogError::InvalidSchema(
            "`file-types` must be a YAML mapping".to_string(),
        ));
    };

    let mut chains: BTreeMap<String, Vec<CompiledPathPolicyRule>> = BTreeMap::new();
    for (k, v) in ft_map {
        let Some(slug) = k.as_str() else {
            return Err(FileTypeCatalogError::InvalidSchema(
                "file-type slug keys must be strings".to_string(),
            ));
        };
        if !is_valid_slug_syntax(slug) {
            return Err(FileTypeCatalogError::InvalidSlug(slug.to_string()));
        }
        let Some(seq) = v.as_sequence() else {
            return Err(FileTypeCatalogError::InvalidSchema(format!(
                "file-type `{slug}` must map to a non-empty list of policy entries"
            )));
        };
        if seq.is_empty() {
            return Err(FileTypeCatalogError::InvalidSchema(format!(
                "file-type `{slug}` policy chain must not be empty"
            )));
        }
        let mut compiled_rules = Vec::with_capacity(seq.len());
        for (index, item) in seq.iter().enumerate() {
            let rule = parse_and_compile_catalog_entry(item).map_err(|error| {
                FileTypeCatalogError::InvalidRule {
                    slug: slug.to_string(),
                    index,
                    error,
                }
            })?;
            compiled_rules.push(rule);
        }
        chains.insert(slug.to_string(), compiled_rules);
    }
    Ok(chains)
}

pub(super) fn validate_file_type_refs(
    chains: &BTreeMap<String, ScopedFileTypeChain>,
) -> Result<(), FileTypeCatalogError> {
    for (slug, chain) in chains {
        for rule in &chain.rules {
            if let Some(refs) = &rule.file_types {
                for target in refs {
                    if !chains.contains_key(target) {
                        return Err(FileTypeCatalogError::UnknownFileTypeRef {
                            slug: slug.clone(),
                            target: target.clone(),
                        });
                    }
                }
            }
        }
    }
    Ok(())
}

pub(super) fn parse_aliases(
    root: &serde_yaml::Mapping,
    chains: &BTreeMap<String, ScopedFileTypeChain>,
    parent: Option<&FileTypeCatalog>,
) -> Result<BTreeMap<String, String>, FileTypeCatalogError> {
    let mut aliases: BTreeMap<String, String> = BTreeMap::new();
    let Some(alias_val) = root.get(Value::String("aliases".to_string())) else {
        return Ok(aliases);
    };
    if alias_val.is_null() && parent.is_some() {
        return Ok(aliases);
    }
    let Some(alias_map) = alias_val.as_mapping() else {
        return Err(FileTypeCatalogError::InvalidSchema(
            "`aliases` must be a YAML mapping".to_string(),
        ));
    };
    for (k, v) in alias_map {
        let Some(alias) = k.as_str() else {
            return Err(FileTypeCatalogError::InvalidSchema(
                "alias keys must be strings".to_string(),
            ));
        };
        let trimmed_alias = alias.trim();
        if trimmed_alias.is_empty() || trimmed_alias != trimmed_alias.to_ascii_lowercase() {
            return Err(FileTypeCatalogError::InvalidAlias {
                alias: alias.to_string(),
                reason: "alias key must be non-empty lowercase".to_string(),
            });
        }
        if let Some(parent_cat) = parent {
            if let Some(origin) = parent_cat.slug_origin(trimmed_alias) {
                return Err(FileTypeCatalogError::ShadowedAlias {
                    alias: trimmed_alias.to_string(),
                    defined_in: origin.to_string(),
                });
            }
            if let Some(origin) = parent_cat.alias_origin(trimmed_alias) {
                return Err(FileTypeCatalogError::ShadowedAlias {
                    alias: trimmed_alias.to_string(),
                    defined_in: origin.to_string(),
                });
            }
        }
        if chains.contains_key(trimmed_alias) {
            return Err(FileTypeCatalogError::InvalidAlias {
                alias: trimmed_alias.to_string(),
                reason: "alias collides with canonical file-type slug".to_string(),
            });
        }
        let Some(target) = v.as_str() else {
            return Err(FileTypeCatalogError::InvalidAlias {
                alias: trimmed_alias.to_string(),
                reason: "alias target must be a string".to_string(),
            });
        };
        if !chains.contains_key(target) {
            return Err(FileTypeCatalogError::InvalidAlias {
                alias: trimmed_alias.to_string(),
                reason: format!("alias targets unknown file-type `{target}`"),
            });
        }
        aliases.insert(trimmed_alias.to_string(), target.to_string());
    }
    Ok(aliases)
}

fn is_valid_slug_syntax(slug: &str) -> bool {
    let mut bytes = slug.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return false;
    }
    bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub(super) fn detect_cycles(
    chains: &BTreeMap<String, ScopedFileTypeChain>,
) -> Result<(), FileTypeCatalogError> {
    let mut state: BTreeMap<&str, VisitState> = BTreeMap::new();
    let mut stack: Vec<&str> = Vec::new();
    for slug in chains.keys() {
        if !state.contains_key(slug.as_str()) {
            dfs_cycle(slug.as_str(), chains, &mut state, &mut stack)?;
        }
    }
    Ok(())
}

fn dfs_cycle<'a>(
    node: &'a str,
    chains: &'a BTreeMap<String, ScopedFileTypeChain>,
    state: &mut BTreeMap<&'a str, VisitState>,
    stack: &mut Vec<&'a str>,
) -> Result<(), FileTypeCatalogError> {
    state.insert(node, VisitState::Visiting);
    stack.push(node);

    if let Some(chain) = chains.get(node) {
        let mut seen_deps: BTreeSet<&str> = BTreeSet::new();
        for rule in &chain.rules {
            if let Some(refs) = &rule.file_types {
                for target in refs {
                    if !seen_deps.insert(target.as_str()) {
                        continue;
                    }
                    match state.get(target.as_str()).copied() {
                        Some(VisitState::Visiting) => {
                            let start = stack
                                .iter()
                                .position(|&s| s == target.as_str())
                                .unwrap_or(0);
                            let mut path: Vec<String> =
                                stack[start..].iter().map(|s| (*s).to_string()).collect();
                            path.push(target.clone());
                            return Err(FileTypeCatalogError::Cycle { path });
                        }
                        Some(VisitState::Visited) => {}
                        None => dfs_cycle(target.as_str(), chains, state, stack)?,
                    }
                }
            }
        }
    }

    stack.pop();
    state.insert(node, VisitState::Visited);
    Ok(())
}

pub(super) fn infer_direct_subsumption(
    chains: &BTreeMap<String, ScopedFileTypeChain>,
) -> BTreeMap<String, Vec<String>> {
    let mut direct: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (slug, chain) in chains {
        let mut children: Vec<String> = Vec::new();
        for rule in &chain.rules {
            if rule.action == PolicyAction::Deny {
                break;
            }
            if matches!(rule.selector, PathPolicySelector::All)
                && rule.match_shebang.is_none()
                && rule.content_class.is_none()
                && rule.content_matcher.is_none()
                && let Some(refs) = &rule.file_types
            {
                for child in refs {
                    if !children.iter().any(|c| c == child) {
                        children.push(child.clone());
                    }
                }
            }
        }
        if !children.is_empty() {
            direct.insert(slug.clone(), children);
        }
    }
    direct
}

pub(super) fn build_extension_index(
    chains: &BTreeMap<String, ScopedFileTypeChain>,
) -> BTreeMap<String, String> {
    let mut index: BTreeMap<String, String> = BTreeMap::new();
    for (slug, chain) in chains {
        for rule in &chain.rules {
            if rule.action == PolicyAction::Deny {
                break;
            }
            if rule.file_types.is_some()
                || rule.match_shebang.is_some()
                || rule.content_class.is_some()
                || rule.content_matcher.is_some()
            {
                continue;
            }
            if let PathPolicySelector::Glob(glob) = &rule.selector
                && let Some(exts) = extract_pure_extension_glob(glob.as_str())
            {
                for ext in exts {
                    index.entry(ext).or_insert_with(|| slug.clone());
                }
            }
        }
    }
    index
}

fn extract_pure_extension_glob(pattern: &str) -> Option<Vec<String>> {
    let ext_part = pattern.strip_prefix("**/*.")?;
    let raw_exts: Vec<&str> =
        if let Some(inner) = ext_part.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            if inner.contains('{') || inner.contains('}') {
                return None;
            }
            inner.split(',').collect()
        } else {
            vec![ext_part]
        };
    if raw_exts.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(raw_exts.len());
    for ext in raw_exts {
        if ext.is_empty() || !ext.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        out.push(ext.to_ascii_lowercase());
    }
    Some(out)
}
