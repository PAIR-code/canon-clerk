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

//! Scope and canon-realm lookup helpers shared by workspace policy evaluation.

use super::PolicyFilePathKind;
use crate::canon::{CANON_FILE_EXT, Canon, CanonSourceKind, resolve_source_info};
use crate::discover::glob_matcher::{GlobPattern, normalize_workspace_path};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PolicyCanonSelector {
    All,
    Default,
    Standard(GlobPattern),
    Extended(GlobPattern),
    Parents(GlobPattern),
    Local(GlobPattern),
}

impl PolicyCanonSelector {
    pub(super) fn matches(
        &self,
        canon_ref: &str,
        canon: &Canon,
        config_scope: Option<&str>,
    ) -> bool {
        match self {
            Self::All => true,
            Self::Default => !is_extended_canon(canon_ref, canon),
            Self::Standard(glob) => {
                if !is_standard_canon(canon_ref, canon) {
                    return false;
                }
                canon_diagnostic_path(canon_ref, canon).is_some_and(|path| glob.is_match(&path))
            }
            Self::Extended(glob) => {
                if !is_extended_canon(canon_ref, canon) {
                    return false;
                }
                canon_diagnostic_path(canon_ref, canon).is_some_and(|path| glob.is_match(&path))
            }
            Self::Local(glob) => {
                if !is_workspace_canon(canon_ref, canon) {
                    return false;
                }
                if canon_scope(canon_ref, canon).as_deref() != config_scope {
                    return false;
                }
                canon_diagnostic_path(canon_ref, canon).is_some_and(|path| glob.is_match(&path))
            }
            Self::Parents(glob) => {
                let Some(child_scope) = config_scope else {
                    return false;
                };
                if !is_workspace_canon(canon_ref, canon) {
                    return false;
                }
                let c_scope = canon_scope(canon_ref, canon);
                if !is_strict_ancestor_scope(c_scope.as_deref(), child_scope) {
                    return false;
                }
                canon_diagnostic_path(canon_ref, canon).is_some_and(|path| glob.is_match(&path))
            }
        }
    }
}

pub(super) fn strip_trailing_canon_ext(pattern: &str) -> &str {
    if pattern.len() >= CANON_FILE_EXT.len()
        && pattern[pattern.len() - CANON_FILE_EXT.len()..].eq_ignore_ascii_case(CANON_FILE_EXT)
    {
        &pattern[..pattern.len() - CANON_FILE_EXT.len()]
    } else {
        pattern
    }
}

pub(super) fn file_scope_chain(file_path: &str) -> Vec<Option<String>> {
    let clean = file_path.trim().replace('\\', "/");
    let trimmed = clean.trim_start_matches("./").trim_matches('/');
    let parent = trimmed.rsplit_once('/').map(|(dir, _)| dir);
    scope_ancestor_chain(parent)
}

pub(super) fn scope_ancestor_chain(start_scope: Option<&str>) -> Vec<Option<String>> {
    let mut chain = Vec::new();
    let mut current = start_scope
        .map(|s| s.trim_matches('/'))
        .filter(|s| !s.is_empty() && *s != ".");
    while let Some(dir) = current {
        chain.push(Some(dir.to_string()));
        current = dir.rsplit_once('/').map(|(parent, _)| parent);
    }
    chain.push(None);
    chain
}

pub(super) fn is_standard_canon(canon_ref: &str, canon: &Canon) -> bool {
    canon.source_kind == Some(CanonSourceKind::Standard) || canon_ref.starts_with("standard:")
}

pub(super) fn is_extended_canon(canon_ref: &str, canon: &Canon) -> bool {
    canon.source_kind == Some(CanonSourceKind::Extended) || canon_ref.starts_with("extended:")
}

pub(super) fn is_inline_canon(canon_ref: &str, canon: &Canon) -> bool {
    canon.source_kind == Some(CanonSourceKind::Inline) || canon_ref.starts_with("inline:")
}

pub(super) fn is_workspace_canon(canon_ref: &str, canon: &Canon) -> bool {
    match canon.source_kind {
        Some(CanonSourceKind::Workspace) => true,
        Some(
            CanonSourceKind::Standard
            | CanonSourceKind::Extended
            | CanonSourceKind::Inline
            | CanonSourceKind::Pack(_),
        ) => false,
        None => resolve_source_info(canon_ref)
            .is_some_and(|info| info.source_kind == CanonSourceKind::Workspace),
    }
}

pub(super) fn canon_scope(canon_ref: &str, canon: &Canon) -> Option<String> {
    if canon.scope.is_some() {
        return canon.scope.clone();
    }
    resolve_source_info(canon_ref).and_then(|info| info.scope.map(|s| s.0))
}

pub(super) fn canon_diagnostic_path(canon_ref: &str, canon: &Canon) -> Option<String> {
    if let Some(diag) = canon.diagnostic_path.as_deref()
        && !diag.is_empty()
    {
        return Some(diag.to_string());
    }
    resolve_source_info(canon_ref)
        .map(|info| info.diagnostic_path)
        .filter(|p| !p.is_empty())
}

pub(super) fn is_strict_ancestor_scope(ancestor: Option<&str>, child: &str) -> bool {
    match ancestor {
        None => true,
        Some(anc) => {
            let clean_anc = anc.trim_matches('/');
            let clean_child = child.trim_matches('/');
            clean_child.starts_with(clean_anc)
                && clean_child.as_bytes().get(clean_anc.len()) == Some(&b'/')
        }
    }
}

/// Classifies a workspace-relative POSIX path with respect to `<scope>/.canons/<filename>`
/// discovery (`SPEC.md` §7.1, §7.5, §7.6).
pub(crate) fn classify_canons_config_file_path(
    rel_path: impl AsRef<Path>,
    filename: &str,
) -> PolicyFilePathKind {
    let raw = rel_path.as_ref().to_string_lossy();
    let Ok(normalized) = normalize_workspace_path(&raw) else {
        return PolicyFilePathKind::Other;
    };
    let segments: Vec<&str> = normalized.split('/').filter(|s| !s.is_empty()).collect();
    if segments.last().copied() != Some(filename) {
        return PolicyFilePathKind::Other;
    }

    let Some(first_canons_idx) = segments.iter().position(|&seg| seg == ".canons") else {
        return PolicyFilePathKind::Other;
    };

    if first_canons_idx + 2 == segments.len() {
        let scope = if first_canons_idx == 0 {
            None
        } else {
            Some(segments[..first_canons_idx].join("/"))
        };
        PolicyFilePathKind::Direct { scope }
    } else {
        PolicyFilePathKind::Nested
    }
}

/// Returns all ignored nested `<filename>` paths inside `.canons/` subdirectories in ascending
/// order (`SPEC.md` §7.1, §7.5, §7.6).
pub(crate) fn detect_nested_canons_config_files<I, P>(
    existing_files: I,
    filename: &str,
) -> Vec<PathBuf>
where
    I: IntoIterator<Item = P>,
    P: AsRef<Path>,
{
    let mut nested: Vec<PathBuf> = existing_files
        .into_iter()
        .filter(|path| {
            matches!(
                classify_canons_config_file_path(path.as_ref(), filename),
                PolicyFilePathKind::Nested
            )
        })
        .map(|path| path.as_ref().to_path_buf())
        .collect();
    nested.sort();
    nested
}
