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

//! Short-circuit evaluation engine for compiled path policy chains (`SPEC.md` §4.2.3, §7.2).

use super::file_type::matches_file_types;
use super::file_type_catalog::FileTypeCatalog;
use super::leaf_modifiers::{matches_content_class_bytes, matches_shebang_bytes};
use super::path_chain::{CompiledPathPolicyRule, PolicyAction};
use std::borrow::Cow;
use std::path::Path;

/// Evaluates an ordered path-only policy chain top-to-bottom (first match wins) against `scope_rel_path`.
///
/// Returns `Some(PolicyAction)` on the first matching rule, or `None` when no rule matches.
pub fn evaluate_path_policy_chain(
    rules: &[CompiledPathPolicyRule],
    scope_rel_path: impl AsRef<Path>,
) -> Option<PolicyAction> {
    evaluate_path_policy_chain_with_content(rules, scope_rel_path, || None)
}

/// Lazy content provider for evaluating `file-type:` peeks, `match-shebang:`, `content-class:`,
/// and content-matching riders (`match-str:` / `match-regex:`) against a single target file.
pub trait FileExhibitContentProvider {
    /// Lazily loads up to 8 KiB of raw post-patch bytes for shebang peeks
    /// or `text`/`binary` sniffing.
    ///
    /// Returns `None` when raw bytes are unavailable (e.g., deleted, missing, or unreadable file).
    fn load_raw_head(&mut self) -> Option<Vec<u8>>;
    /// Lazily loads full scannable post-patch UTF-8 content for `match-str:` / `match-regex:`.
    ///
    /// Returns `None` when UTF-8 content cannot be scanned (e.g., deleted, binary, non-UTF-8,
    /// missing, or oversized file).
    fn load_content(&mut self) -> Option<&str>;
}

/// Evaluates an ordered path (and optional `file-type:` / leaf modifier / content) policy chain
/// top-to-bottom (first match wins).
///
/// Short-circuits on path selectors: `load_content` is invoked lazily at most once per file,
/// and only when a rule with a content-dependent modifier matches `scope_rel_path`.
/// When `load_content` returns `None` (e.g. deleted, binary, missing, or oversized file),
/// content-qualified rules evaluate as non-matching.
///
/// Returns `Some(PolicyAction)` on the first matching rule, or `None` when no rule matches.
pub fn evaluate_path_policy_chain_with_content<'a, F>(
    rules: &[CompiledPathPolicyRule],
    scope_rel_path: impl AsRef<Path>,
    mut load_content: F,
) -> Option<PolicyAction>
where
    F: FnMut() -> Option<Cow<'a, str>>,
{
    let scope_rel_path = scope_rel_path.as_ref().to_string_lossy();
    let mut cached_content: Option<Option<Cow<'a, str>>> = None;

    for rule in rules {
        if !rule.selector.matches(&scope_rel_path) {
            continue;
        }
        if let Some(tags) = &rule.file_types {
            let matched = matches_file_types(&scope_rel_path, tags, &mut || {
                cached_content
                    .get_or_insert_with(&mut load_content)
                    .as_deref()
                    .map(|s| s.as_bytes().to_vec())
            });
            if !matched {
                continue;
            }
        }
        if let Some(shebangs) = &rule.match_shebang {
            let content_opt = cached_content.get_or_insert_with(&mut load_content);
            let matched = content_opt
                .as_deref()
                .is_some_and(|s| matches_shebang_bytes(s.as_bytes(), shebangs));
            if !matched {
                continue;
            }
        }
        if let Some(class) = rule.content_class {
            let content_opt = cached_content.get_or_insert_with(&mut load_content);
            let matched = content_opt
                .as_deref()
                .is_some_and(|s| matches_content_class_bytes(s.as_bytes(), class));
            if !matched {
                continue;
            }
        }
        let Some(matcher) = &rule.content_matcher else {
            return Some(rule.action);
        };
        let content_opt = cached_content.get_or_insert_with(&mut load_content);
        if let Some(content) = content_opt.as_deref()
            && matcher.matches(content)
        {
            return Some(rule.action);
        }
    }
    None
}

/// Target file path pair for evaluating a scoped `trigger-policy-chain:` against a [`FileTypeCatalog`].
#[derive(Debug, Clone, Copy)]
pub struct PathPolicyTarget<'a> {
    /// Target file path relative to the evaluating canon's scope (matched by rule path selectors).
    pub scope_rel_path: &'a Path,
    /// Target file path relative to the repository root (anchored to each `file-type`'s defining scope).
    pub workspace_rel_path: &'a Path,
}

/// Evaluates an ordered path, `file-type:`, `match-shebang:`, `content-class:`, and content policy
/// chain top-to-bottom (first match wins) using a [`FileExhibitContentProvider`] for separate lazy
/// raw-head byte loading and full UTF-8 content loading.
///
/// Returns `Some(PolicyAction)` on the first matching rule, or `None` when no rule matches.
pub fn evaluate_path_policy_chain_with_exhibits<P: FileExhibitContentProvider>(
    rules: &[CompiledPathPolicyRule],
    scope_rel_path: impl AsRef<Path>,
    provider: &mut P,
) -> Option<PolicyAction> {
    let path = scope_rel_path.as_ref();
    evaluate_path_policy_chain_with_catalog(
        rules,
        PathPolicyTarget {
            scope_rel_path: path,
            workspace_rel_path: path,
        },
        FileTypeCatalog::builtin(),
        provider,
    )
}

/// Evaluates an ordered path, `file-type:`, `match-shebang:`, `content-class:`, and content policy
/// chain top-to-bottom (first match wins) against `catalog` and `target`, matching rule path
/// selectors against `target.scope_rel_path` and `file-type:` chains against
/// `target.workspace_rel_path` (anchored to each `file-type`'s defining scope per `SPEC.md` §7.5).
///
/// Returns `Some(PolicyAction)` on the first matching rule, or `None` when no rule matches.
pub fn evaluate_path_policy_chain_with_catalog<P: FileExhibitContentProvider>(
    rules: &[CompiledPathPolicyRule],
    target: PathPolicyTarget<'_>,
    catalog: &FileTypeCatalog,
    provider: &mut P,
) -> Option<PolicyAction> {
    let scope_rel_path = target.scope_rel_path.to_string_lossy();
    let workspace_rel_path = target.workspace_rel_path.to_string_lossy();
    let mut cached_head: Option<Option<Vec<u8>>> = None;

    for rule in rules {
        if !rule.selector.matches(&scope_rel_path) {
            continue;
        }
        if let Some(tags) = &rule.file_types
            && !catalog.matches_tags_with_provider(&workspace_rel_path, tags, provider)
        {
            continue;
        }
        if let Some(shebangs) = &rule.match_shebang {
            let head = cached_head.get_or_insert_with(|| provider.load_raw_head());
            let matched = head
                .as_deref()
                .is_some_and(|bytes| matches_shebang_bytes(bytes, shebangs));
            if !matched {
                continue;
            }
        }
        if let Some(class) = rule.content_class {
            let head = cached_head.get_or_insert_with(|| provider.load_raw_head());
            let matched = head
                .as_deref()
                .is_some_and(|bytes| matches_content_class_bytes(bytes, class));
            if !matched {
                continue;
            }
        }
        let Some(matcher) = &rule.content_matcher else {
            return Some(rule.action);
        };
        if let Some(content) = provider.load_content()
            && matcher.matches(content)
        {
            return Some(rule.action);
        }
    }
    None
}
