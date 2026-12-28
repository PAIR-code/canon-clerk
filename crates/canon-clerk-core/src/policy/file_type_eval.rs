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

//! Short-circuit evaluator (zero-I/O static fast path + lazy cached 8 KiB head +
//! lazy full UTF-8 content scan) for declarative `file-types.yaml` policy chains (`SPEC.md` §4.2.3).

use super::file_type_catalog::FileTypeCatalog;
use super::leaf_modifiers::{matches_content_class_bytes, matches_shebang_bytes};
use super::path_chain::{PathPolicySelector, PolicyAction};
use super::path_chain_eval::FileExhibitContentProvider;
use std::borrow::Cow;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StaticEval {
    Allow,
    Deny,
    Indeterminate,
}

struct HeadOnlyProvider<'a, F> {
    load_raw_head: &'a mut F,
    cached_head: Option<Option<Vec<u8>>>,
}

impl<F> FileExhibitContentProvider for HeadOnlyProvider<'_, F>
where
    F: FnMut() -> Option<Vec<u8>>,
{
    fn load_raw_head(&mut self) -> Option<Vec<u8>> {
        self.cached_head
            .get_or_insert_with(&mut *self.load_raw_head)
            .clone()
    }

    fn load_content(&mut self) -> Option<&str> {
        let head = self
            .cached_head
            .get_or_insert_with(&mut *self.load_raw_head);
        head.as_deref()
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
    }
}

impl FileTypeCatalog {
    /// Returns `true` when `workspace_rel_path` matches any canonical tag in `required_tags`,
    /// and `false` otherwise (`SPEC.md` §4.2.3, §7.5).
    ///
    /// Each `file-type` chain's path globs are evaluated relative to its defining scope
    /// (`None` / repository root for built-ins and root `.canons/file-types.yaml`).
    /// Preserves zero-I/O short-circuiting whenever any static branch allows (or all branches
    /// definitively deny without I/O), and lazily caches `load_raw_head` at most once otherwise.
    pub fn matches_tags<F>(
        &self,
        workspace_rel_path: impl AsRef<Path>,
        required_tags: &[String],
        load_raw_head: &mut F,
    ) -> bool
    where
        F: FnMut() -> Option<Vec<u8>>,
    {
        let mut provider = HeadOnlyProvider {
            load_raw_head,
            cached_head: None,
        };
        self.matches_tags_with_provider(workspace_rel_path, required_tags, &mut provider)
    }

    /// Returns `true` when `workspace_rel_path` matches any canonical tag in `required_tags` using
    /// `provider` for lazy raw-head and full UTF-8 content lookups, and `false` otherwise
    /// (`SPEC.md` §4.2.3, §7.5).
    ///
    /// Each `file-type` chain's path globs are evaluated relative to its defining scope
    /// (`None` / repository root for built-ins and root `.canons/file-types.yaml`).
    pub fn matches_tags_with_provider<P: FileExhibitContentProvider>(
        &self,
        workspace_rel_path: impl AsRef<Path>,
        required_tags: &[String],
        provider: &mut P,
    ) -> bool {
        let workspace_rel_path = workspace_rel_path.as_ref().to_string_lossy();
        let mut needs_io = Vec::new();
        for tag in required_tags {
            match self.eval_chain_static(tag, &workspace_rel_path) {
                StaticEval::Allow => return true,
                StaticEval::Deny => {}
                StaticEval::Indeterminate => needs_io.push(tag.as_str()),
            }
        }
        if needs_io.is_empty() {
            return false;
        }
        let mut cached_head: Option<Option<Vec<u8>>> = None;
        needs_io.into_iter().any(|tag| {
            self.eval_chain_with_provider(tag, &workspace_rel_path, &mut cached_head, provider)
        })
    }

    /// Returns all canonical `file-type:` slugs that match `workspace_rel_path` strictly via
    /// zero-I/O static path/extension/basename rules, in ascending lexicographical order.
    pub(crate) fn classify_path_static(&self, workspace_rel_path: &str) -> Vec<String> {
        self.slugs()
            .filter(|slug| self.eval_chain_static(slug, workspace_rel_path) == StaticEval::Allow)
            .map(str::to_string)
            .collect()
    }

    /// Returns `true` when every file matching `pattern` is statically guaranteed by this catalog
    /// to carry at least one `file-type` tag subsumed by `earlier_types`, and `false` otherwise.
    pub(crate) fn file_types_cover_glob(&self, earlier_types: &[String], pattern: &str) -> bool {
        if earlier_types.is_empty() {
            return false;
        }
        let trimmed = pattern.trim().trim_start_matches("./");
        if trimmed.is_empty() {
            return false;
        }

        if !trimmed.contains(['*', '?', '[', '{']) {
            let static_tags = self.classify_path_static(trimmed);
            if static_tags
                .iter()
                .any(|tag| earlier_types.iter().any(|e| self.subsumes(e, tag)))
            {
                return true;
            }
        }

        if self
            .glob_rule_implied_slugs(trimmed)
            .any(|slug| earlier_types.iter().any(|e| self.subsumes(e, slug)))
        {
            return true;
        }

        if let Some(inferred) = self.infer_glob_file_types(trimmed)
            && self.subsumes_set(earlier_types, &inferred)
        {
            return true;
        }

        false
    }

    fn glob_rule_implied_slugs<'a>(&'a self, trimmed: &'a str) -> impl Iterator<Item = &'a str> {
        self.chains().iter().filter_map(move |(slug, chain)| {
            if chain.defining_scope.is_some() {
                return None;
            }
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
                if let PathPolicySelector::Glob(glob) = &rule.selector {
                    let rule_pat = glob.as_str().trim().trim_start_matches("./");
                    let matches_rule = rule_pat == trimmed
                        || rule_pat.strip_prefix("**/").is_some_and(|rest| {
                            trimmed.ends_with(rest)
                                && trimmed.len() > rest.len()
                                && trimmed.as_bytes()[trimmed.len() - rest.len() - 1] == b'/'
                        });
                    if matches_rule {
                        return Some(slug.as_str());
                    }
                }
            }
            None
        })
    }

    /// Returns all canonical `file-type:` slugs that match `workspace_rel_path` using static rules
    /// plus the pre-read bounded 8 KiB `raw_head` prefix (shebang / content-class / head content),
    /// in ascending lexicographical order.
    pub(crate) fn classify_path_with_head(
        &self,
        workspace_rel_path: &str,
        raw_head: &[u8],
    ) -> Vec<String> {
        let mut head_loaded = || Some(raw_head.to_vec());
        let mut provider = HeadOnlyProvider {
            load_raw_head: &mut head_loaded,
            cached_head: Some(Some(raw_head.to_vec())),
        };
        let mut cached_head: Option<Option<Vec<u8>>> = Some(Some(raw_head.to_vec()));
        self.slugs()
            .filter(|slug| {
                self.eval_chain_with_provider(
                    slug,
                    workspace_rel_path,
                    &mut cached_head,
                    &mut provider,
                )
            })
            .map(str::to_string)
            .collect()
    }

    fn eval_chain_static(&self, slug: &str, workspace_rel_path: &str) -> StaticEval {
        let Some(chain) = self.chain_for(slug) else {
            return StaticEval::Deny;
        };
        let Some(rel_path) =
            strip_defining_scope(workspace_rel_path, chain.defining_scope.as_deref())
        else {
            return StaticEval::Deny;
        };
        let norm_path = lowercase_extension_in_path(rel_path);
        for rule in &chain.rules {
            if !rule.selector.matches(&norm_path) {
                continue;
            }
            if let Some(tags) = &rule.file_types {
                let mut any_indeterminate = false;
                let mut any_allow = false;
                for child in tags {
                    match self.eval_chain_static(child, workspace_rel_path) {
                        StaticEval::Allow => {
                            any_allow = true;
                            break;
                        }
                        StaticEval::Indeterminate => any_indeterminate = true,
                        StaticEval::Deny => {}
                    }
                }
                if !any_allow {
                    if any_indeterminate {
                        return StaticEval::Indeterminate;
                    }
                    continue;
                }
            }
            if rule.match_shebang.is_some()
                || rule.content_class.is_some()
                || rule.content_matcher.is_some()
            {
                return StaticEval::Indeterminate;
            }
            return match rule.action {
                PolicyAction::Allow => StaticEval::Allow,
                PolicyAction::Deny => StaticEval::Deny,
            };
        }
        StaticEval::Deny
    }

    fn eval_chain_with_provider<P: FileExhibitContentProvider>(
        &self,
        slug: &str,
        workspace_rel_path: &str,
        cached_head: &mut Option<Option<Vec<u8>>>,
        provider: &mut P,
    ) -> bool {
        let Some(chain) = self.chain_for(slug) else {
            return false;
        };
        let Some(rel_path) =
            strip_defining_scope(workspace_rel_path, chain.defining_scope.as_deref())
        else {
            return false;
        };
        let norm_path = lowercase_extension_in_path(rel_path);
        for rule in &chain.rules {
            if !rule.selector.matches(&norm_path) {
                continue;
            }
            if let Some(tags) = &rule.file_types
                && !tags.iter().any(|child| {
                    self.eval_chain_with_provider(child, workspace_rel_path, cached_head, provider)
                })
            {
                continue;
            }
            if let Some(shebangs) = &rule.match_shebang {
                let head = cached_head.get_or_insert_with(|| provider.load_raw_head());
                if !head
                    .as_deref()
                    .is_some_and(|bytes| matches_shebang_bytes(bytes, shebangs))
                {
                    continue;
                }
            }
            if let Some(class) = rule.content_class {
                let head = cached_head.get_or_insert_with(|| provider.load_raw_head());
                if !head
                    .as_deref()
                    .is_some_and(|bytes| matches_content_class_bytes(bytes, class))
                {
                    continue;
                }
            }
            if let Some(matcher) = &rule.content_matcher {
                let matched = provider
                    .load_content()
                    .is_some_and(|text| matcher.matches(text));
                if !matched {
                    continue;
                }
            }
            return rule.action == PolicyAction::Allow;
        }
        false
    }
}

fn strip_defining_scope<'a>(
    workspace_rel_path: &'a str,
    defining_scope: Option<&str>,
) -> Option<&'a str> {
    let trimmed = workspace_rel_path.trim_start_matches("./");
    let Some(scope) = defining_scope else {
        return Some(trimmed);
    };
    let scope = scope.trim_matches('/');
    if scope.is_empty() {
        return Some(trimmed);
    }
    trimmed
        .strip_prefix(scope)
        .and_then(|rest| rest.strip_prefix('/'))
}

/// Normalizes only the extension suffix of `path`'s basename to lowercase so extension globs
/// match case-insensitively (e.g. `.YAML`, `.RS`) while directory names and filenames
/// (`Dockerfile`, `Makefile`, `Jenkinsfile`, `BUILD.bazel`, `LICENSE`) stay case-sensitive.
fn lowercase_extension_in_path(path: &str) -> Cow<'_, str> {
    let (dir_prefix, basename) = match path.rsplit_once('/') {
        Some((dir, base)) => (Some(dir), base),
        None => (None, path),
    };
    let (leading_dot, rest) = match basename.strip_prefix('.') {
        Some(stripped) => (".", stripped),
        None => ("", basename),
    };
    let Some((stem, ext)) = rest.rsplit_once('.') else {
        return Cow::Borrowed(path);
    };
    if ext.is_empty() || !ext.bytes().any(|b| b.is_ascii_uppercase()) {
        return Cow::Borrowed(path);
    }
    let lower_ext = ext.to_ascii_lowercase();
    match dir_prefix {
        Some(dir) => Cow::Owned(format!("{dir}/{leading_dot}{stem}.{lower_ext}")),
        None => Cow::Owned(format!("{leading_dot}{stem}.{lower_ext}")),
    }
}
