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
use super::path_chain::PolicyAction;
use super::path_chain_eval::FileExhibitContentProvider;
use std::borrow::Cow;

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
    /// Evaluates whether `scope_rel_path` matches any canonical tag in `required_tags`.
    ///
    /// Preserves zero-I/O short-circuiting whenever any static branch allows (or all branches
    /// definitively deny without I/O), and lazily caches `load_raw_head` at most once otherwise.
    pub fn matches_tags<F>(
        &self,
        scope_rel_path: &str,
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
        self.matches_tags_with_provider(scope_rel_path, required_tags, &mut provider)
    }

    /// Evaluates whether `scope_rel_path` matches any canonical tag in `required_tags`,
    /// preserving strict short-circuit I/O cost order: zero-I/O static path/glob pass first,
    /// then lazy 8 KiB raw-head peeks (`match-shebang:` / `content-class:`), and finally lazy
    /// full UTF-8 content scans (`match-str:` / `match-regex:`).
    pub fn matches_tags_with_provider<P: FileExhibitContentProvider>(
        &self,
        scope_rel_path: &str,
        required_tags: &[String],
        provider: &mut P,
    ) -> bool {
        let norm_path = lowercase_extension_in_path(scope_rel_path);
        let mut needs_io = Vec::new();
        for tag in required_tags {
            match self.eval_chain_static(tag, &norm_path) {
                StaticEval::Allow => return true,
                StaticEval::Deny => {}
                StaticEval::Indeterminate => needs_io.push(tag.as_str()),
            }
        }
        if needs_io.is_empty() {
            return false;
        }
        let mut cached_head: Option<Option<Vec<u8>>> = None;
        needs_io
            .into_iter()
            .any(|tag| self.eval_chain_with_provider(tag, &norm_path, &mut cached_head, provider))
    }

    fn eval_chain_static(&self, slug: &str, norm_path: &str) -> StaticEval {
        let Some(rules) = self.rules_for(slug) else {
            return StaticEval::Deny;
        };
        for rule in rules {
            if !rule.selector.matches(norm_path) {
                continue;
            }
            if let Some(tags) = &rule.file_types {
                let mut any_indeterminate = false;
                let mut any_allow = false;
                for child in tags {
                    match self.eval_chain_static(child, norm_path) {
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
        norm_path: &str,
        cached_head: &mut Option<Option<Vec<u8>>>,
        provider: &mut P,
    ) -> bool {
        let Some(rules) = self.rules_for(slug) else {
            return false;
        };
        for rule in rules {
            if !rule.selector.matches(norm_path) {
                continue;
            }
            if let Some(tags) = &rule.file_types
                && !tags.iter().any(|child| {
                    self.eval_chain_with_provider(child, norm_path, cached_head, provider)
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
