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

//! Canon corpus filtering, `--canon` glob compilation, and active statutory corpus counting.

use super::DiscoverError;
use super::glob_matcher::{
    DEFAULT_CANON_GLOB, GlobPattern, is_wildcard_pattern, normalize_workspace_path,
};
use crate::canon::{CANON_FILE_EXT, Canon, CanonSourceKind};
use crate::policy::WorkspacePolicySet;
use std::collections::BTreeMap;

/// Structured selection filters for [`filter_canons`].
pub(super) struct CanonFilterOptions<'a> {
    pub(super) canon_patterns: &'a [String],
    pub(super) include_standard_canons: bool,
    pub(super) include_workspace_canons: bool,
}

/// Filters loaded workspace and inline canons according to `--canon`, `--no-standard-canons`, and
/// isolated `--canon-name` selection flags.
///
/// # Errors
///
/// Returns [`DiscoverError::InvalidGlob`] if any `--canon` pattern has invalid glob syntax,
/// or [`DiscoverError::PathEscapesWorkspace`] if any pattern contains `..` directory traversal.
pub(super) fn filter_canons<'a>(
    workspace_canons: &'a BTreeMap<String, Canon>,
    inline_canons: &'a BTreeMap<String, Canon>,
    options: &CanonFilterOptions<'_>,
) -> Result<BTreeMap<String, &'a Canon>, DiscoverError> {
    let matchers = compile_canon_filter_globs(options.canon_patterns)?;
    let mut out = BTreeMap::new();

    for (key, canon) in workspace_canons {
        if !options.include_standard_canons && canon.source_kind == Some(CanonSourceKind::Standard)
        {
            continue;
        }
        if !options.include_workspace_canons
            && !matches!(
                canon.source_kind,
                Some(CanonSourceKind::Standard | CanonSourceKind::Inline)
            )
        {
            continue;
        }
        if matchers.is_empty() || matchers.iter().any(|m| m.is_match(key)) {
            out.insert(key.clone(), canon);
        }
    }

    for (key, canon) in inline_canons {
        out.insert(key.clone(), canon);
    }

    Ok(out)
}

/// Counts policy-considered (active) canons eligible under `.canons/policy-chains.yaml`.
pub(super) fn count_active_corpus(
    filtered_canons: &BTreeMap<String, &Canon>,
    active_policy: Option<&WorkspacePolicySet>,
) -> usize {
    match active_policy {
        None => filtered_canons.len(),
        Some(policy) => filtered_canons
            .iter()
            .filter(|(canon_ref, canon)| policy.is_policy_active(canon_ref, canon))
            .count(),
    }
}

/// Compiles `--canon <path|glob>` patterns into [`GlobPattern`]s, expanding directory, `standard:`,
/// `extended:`, and `inline:` prefixes.
pub(crate) fn compile_canon_filter_globs(
    canon_patterns: &[String],
) -> Result<Vec<GlobPattern>, DiscoverError> {
    let mut compiled = Vec::new();
    for raw in canon_patterns {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((realm_prefix, rest)) = trimmed
            .strip_prefix("standard:")
            .map(|r| ("standard:", r))
            .or_else(|| trimmed.strip_prefix("extended:").map(|r| ("extended:", r)))
        {
            let clean_rest = rest.trim_start_matches('/').trim_end_matches('/');
            if clean_rest.is_empty() || clean_rest == "**" || clean_rest == "*" {
                compiled.push(GlobPattern::parse(&format!("{realm_prefix}*/**"))?);
                continue;
            }
            if clean_rest
                .replace('\\', "/")
                .split('/')
                .any(|seg| seg == "..")
            {
                return Err(DiscoverError::PathEscapesWorkspace { path: raw.clone() });
            }
            let normalized_rest = if !is_wildcard_pattern(clean_rest)
                && clean_rest.len() >= CANON_FILE_EXT.len()
                && clean_rest[clean_rest.len() - CANON_FILE_EXT.len()..]
                    .eq_ignore_ascii_case(CANON_FILE_EXT)
            {
                &clean_rest[..clean_rest.len() - CANON_FILE_EXT.len()]
            } else {
                clean_rest
            };
            let canonical = format!("{realm_prefix}{normalized_rest}");
            compiled.push(GlobPattern::parse(&canonical)?);
            if !is_wildcard_pattern(normalized_rest) && !normalized_rest.contains('/') {
                compiled.push(GlobPattern::parse(&format!("{canonical}/**"))?);
            }
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("inline:") {
            let clean_rest = rest.trim_start_matches('/').trim_end_matches('/');
            if clean_rest.is_empty() || clean_rest == "**" || clean_rest == "*" {
                compiled.push(GlobPattern::parse("inline:**")?);
                continue;
            }
            if clean_rest
                .replace('\\', "/")
                .split('/')
                .any(|seg| seg == "..")
            {
                return Err(DiscoverError::PathEscapesWorkspace { path: raw.clone() });
            }
            let normalized_rest = if !is_wildcard_pattern(clean_rest)
                && clean_rest.len() >= CANON_FILE_EXT.len()
                && clean_rest[clean_rest.len() - CANON_FILE_EXT.len()..]
                    .eq_ignore_ascii_case(CANON_FILE_EXT)
            {
                &clean_rest[..clean_rest.len() - CANON_FILE_EXT.len()]
            } else {
                clean_rest
            };
            let canonical = format!("inline:{normalized_rest}");
            compiled.push(GlobPattern::parse(&canonical)?);
            continue;
        }

        let normalized = normalize_workspace_path(trimmed)
            .map_err(|_| DiscoverError::PathEscapesWorkspace { path: raw.clone() })?;
        compiled.push(GlobPattern::parse(&normalized)?);
        if !normalized.ends_with(CANON_FILE_EXT) && !is_wildcard_pattern(&normalized) {
            let dir_glob = if normalized == "." {
                DEFAULT_CANON_GLOB.to_string()
            } else {
                format!("{normalized}/**/*{CANON_FILE_EXT}")
            };
            compiled.push(GlobPattern::parse(&dir_glob)?);
        }
    }
    Ok(compiled)
}
