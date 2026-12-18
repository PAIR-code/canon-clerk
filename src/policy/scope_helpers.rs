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

use crate::canon::{Canon, CanonSourceKind, resolve_source_info};

pub(super) fn is_builtin_canon(canon_ref: &str, canon: &Canon) -> bool {
    canon.source_kind == Some(CanonSourceKind::Builtin) || canon_ref.starts_with("builtin:")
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
            CanonSourceKind::Builtin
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
