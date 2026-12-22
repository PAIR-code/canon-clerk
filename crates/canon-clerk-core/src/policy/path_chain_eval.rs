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

use super::file_type::{is_binary_bytes, matches_file_types};
use super::file_type_catalog::FileTypeCatalog;
use super::leaf_modifiers::{matches_content_class_bytes, matches_shebang_bytes};
use super::path_chain::{CompiledPathPolicyRule, PolicyAction};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Tri-state result of offline deterministic trigger-policy-chain evaluation when
/// `semantic-class:` modifiers may be present (`SPEC.md` §4.2.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TriggerEvalOutcome {
    /// Deterministically allowed (no semantic classification required).
    Allow,
    /// Deterministically denied (including implicit trailing `deny: all`).
    Deny,
    /// Outcome depends on lazy `classify` scores for the listed canonical `semantic-class:` slugs.
    PendingSemantic(BTreeSet<String>),
}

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
        FileTypeCatalog::embedded(),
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
    let mut cached_head: Option<Option<Vec<u8>>> = None;

    for rule in rules {
        if !rule.selector.matches(&scope_rel_path) {
            continue;
        }
        if let Some(tags) = &rule.file_types
            && !catalog.matches_tags_with_provider(target.workspace_rel_path, tags, provider)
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

fn deterministic_predicates_match<P: FileExhibitContentProvider>(
    rule: &CompiledPathPolicyRule,
    scope_rel_path: &str,
    workspace_rel_path: &Path,
    catalog: &FileTypeCatalog,
    provider: &mut P,
    cached_head: &mut Option<Option<Vec<u8>>>,
) -> bool {
    if !rule.selector.matches(scope_rel_path) {
        return false;
    }
    if let Some(tags) = &rule.file_types
        && !catalog.matches_tags_with_provider(workspace_rel_path, tags, provider)
    {
        return false;
    }
    if let Some(shebangs) = &rule.match_shebang {
        let head = cached_head.get_or_insert_with(|| provider.load_raw_head());
        let matched = head
            .as_deref()
            .is_some_and(|bytes| matches_shebang_bytes(bytes, shebangs));
        if !matched {
            return false;
        }
    }
    if let Some(class) = rule.content_class {
        let head = cached_head.get_or_insert_with(|| provider.load_raw_head());
        let matched = head
            .as_deref()
            .is_some_and(|bytes| matches_content_class_bytes(bytes, class));
        if !matched {
            return false;
        }
    }
    if let Some(matcher) = &rule.content_matcher {
        let matched = provider
            .load_content()
            .is_some_and(|content| matcher.matches(content));
        if !matched {
            return false;
        }
    }
    true
}

fn is_scannable_text_exhibit<P: FileExhibitContentProvider>(
    provider: &mut P,
    cached_head: &mut Option<Option<Vec<u8>>>,
) -> bool {
    let head = cached_head.get_or_insert_with(|| provider.load_raw_head());
    head.as_deref().is_some_and(|bytes| !is_binary_bytes(bytes))
}

/// Evaluates a `trigger-policy-chain:` offline with deferred `semantic-class:` resolution
/// (`SPEC.md` §4.2.3).
///
/// Short-circuits strictly in cost order. When evaluation reaches a rule with `semantic-class:`
/// whose deterministic predicates match a scannable text exhibit, checks whether all reachable
/// outcomes in the remaining suffix share the same polarity (`Allow` or `Deny`, including the
/// implicit trailing `deny: all`). Polarity-uniform suffixes resolve deterministically with zero
/// LLM calls; otherwise returns [`TriggerEvalOutcome::PendingSemantic`] with the exact union of
/// `semantic-class:` slugs needed to resolve the chain.
pub fn evaluate_trigger_policy_chain_deferred<P: FileExhibitContentProvider>(
    rules: &[CompiledPathPolicyRule],
    target: PathPolicyTarget<'_>,
    catalog: &FileTypeCatalog,
    provider: &mut P,
) -> TriggerEvalOutcome {
    let scope_rel_path = target.scope_rel_path.to_string_lossy();
    let mut cached_head: Option<Option<Vec<u8>>> = None;

    for (idx, rule) in rules.iter().enumerate() {
        if !deterministic_predicates_match(
            rule,
            &scope_rel_path,
            target.workspace_rel_path,
            catalog,
            provider,
            &mut cached_head,
        ) {
            continue;
        }

        let Some(classes) = &rule.semantic_classes else {
            return match rule.action {
                PolicyAction::Allow => TriggerEvalOutcome::Allow,
                PolicyAction::Deny => TriggerEvalOutcome::Deny,
            };
        };

        // Fail closed on deleted, binary, or unreadable files.
        if !is_scannable_text_exhibit(provider, &mut cached_head) {
            continue;
        }

        // Polarity-uniform suffix check across this rule and all reachable subsequent rules.
        let mut can_allow = rule.action == PolicyAction::Allow;
        let mut can_deny = rule.action == PolicyAction::Deny;
        let mut demanded: BTreeSet<String> = classes.iter().cloned().collect();
        let mut hit_unconditional_terminator = false;

        for later in &rules[idx + 1..] {
            if !deterministic_predicates_match(
                later,
                &scope_rel_path,
                target.workspace_rel_path,
                catalog,
                provider,
                &mut cached_head,
            ) {
                continue;
            }
            match later.action {
                PolicyAction::Allow => can_allow = true,
                PolicyAction::Deny => can_deny = true,
            }
            if let Some(later_classes) = &later.semantic_classes {
                demanded.extend(later_classes.iter().cloned());
            } else {
                hit_unconditional_terminator = true;
                break;
            }
        }

        if !hit_unconditional_terminator {
            // Implicit trailing `deny: all` is reachable if all semantic rules miss.
            can_deny = true;
        }

        return match (can_allow, can_deny) {
            (true, false) => TriggerEvalOutcome::Allow,
            (false, true) => TriggerEvalOutcome::Deny,
            _ => TriggerEvalOutcome::PendingSemantic(demanded),
        };
    }

    TriggerEvalOutcome::Deny
}

/// Evaluates a `trigger-policy-chain:` with persisted per-exhibit `semantic-class:` scores
/// folded at `threshold` (`score >= threshold`, `SPEC.md` §4.2.3).
///
/// Returns [`PolicyAction::Allow`] when the chain resolves to `allow`, or [`PolicyAction::Deny`]
/// when it resolves to `deny` or falls through to the implicit trailing `deny: all`.
pub fn evaluate_trigger_policy_chain_with_semantic_scores<P: FileExhibitContentProvider>(
    rules: &[CompiledPathPolicyRule],
    target: PathPolicyTarget<'_>,
    catalog: &FileTypeCatalog,
    provider: &mut P,
    exhibit_scores: &BTreeMap<String, f64>,
    threshold: f64,
) -> PolicyAction {
    let scope_rel_path = target.scope_rel_path.to_string_lossy();
    let mut cached_head: Option<Option<Vec<u8>>> = None;

    for rule in rules {
        if !deterministic_predicates_match(
            rule,
            &scope_rel_path,
            target.workspace_rel_path,
            catalog,
            provider,
            &mut cached_head,
        ) {
            continue;
        }
        if let Some(classes) = &rule.semantic_classes {
            if !is_scannable_text_exhibit(provider, &mut cached_head) {
                continue;
            }
            let matched = classes
                .iter()
                .any(|slug| exhibit_scores.get(slug).copied().unwrap_or(0.0) >= threshold);
            if !matched {
                continue;
            }
        }
        return rule.action;
    }

    PolicyAction::Deny
}
