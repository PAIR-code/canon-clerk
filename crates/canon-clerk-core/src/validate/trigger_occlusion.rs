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

//! Conservative set-inclusion occlusion checks for `trigger-policy-chain:` rules (`SPEC.md` §4.2.3).

use super::rules_trigger_chain::is_bare_catch_all_glob;
use crate::policy::{ContentClass, FileTypeCatalog, PathPolicyEntry, shebang_set_subsumes};

fn path_subsumes(earlier: &PathPolicyEntry, later: &PathPolicyEntry) -> bool {
    let earlier_pat = earlier.pattern.trim().trim_start_matches("./");
    let later_pat = later.pattern.trim().trim_start_matches("./");
    earlier.is_all() || is_bare_catch_all_glob(earlier_pat) || earlier_pat == later_pat
}

fn later_requires_readable_text(later: &PathPolicyEntry) -> bool {
    later.content_class == Some(ContentClass::Text)
        || later.match_shebang.is_some()
        || later.content_matcher.is_some()
        || later.semantic_classes.is_some()
}

fn later_requires_readable_head(later: &PathPolicyEntry) -> bool {
    later.content_class.is_some()
        || later.match_shebang.is_some()
        || later.content_matcher.is_some()
        || later.semantic_classes.is_some()
}

fn file_types_cover_later(
    earlier_types: &[String],
    later: &PathPolicyEntry,
    catalog: &FileTypeCatalog,
) -> bool {
    if let Some(later_types) = later.file_types.as_deref() {
        return catalog.subsumes_set(earlier_types, later_types);
    }
    if !later.is_all() {
        if let Some(inferred) = catalog.infer_glob_file_types(&later.pattern)
            && catalog.subsumes_set(earlier_types, &inferred)
        {
            return true;
        }
        if catalog.glob_implies_ci_config(&later.pattern)
            && catalog.subsumes_set(earlier_types, &["ci-config".to_string()])
        {
            return true;
        }
        if catalog.glob_implies_canon(&later.pattern)
            && catalog.subsumes_set(earlier_types, &["canon".to_string()])
        {
            return true;
        }
    }
    false
}

/// Returns `true` when `earlier` strictly subsumes `later` across all constrained dimensions.
pub(super) fn entry_occludes(
    earlier: &PathPolicyEntry,
    later: &PathPolicyEntry,
    catalog: &FileTypeCatalog,
) -> bool {
    if earlier.content_matcher.is_some() || !path_subsumes(earlier, later) {
        return false;
    }
    if let Some(earlier_types) = earlier.file_types.as_deref()
        && !file_types_cover_later(earlier_types, later, catalog)
    {
        return false;
    }
    if let Some(earlier_shebangs) = earlier.match_shebang.as_deref() {
        let Some(later_shebangs) = later.match_shebang.as_deref() else {
            return false;
        };
        if !shebang_set_subsumes(earlier_shebangs, later_shebangs) {
            return false;
        }
    }
    if let Some(earlier_class) = earlier.content_class {
        let class_covered = match earlier_class {
            ContentClass::Text => later_requires_readable_text(later),
            ContentClass::Binary => later.content_class == Some(ContentClass::Binary),
        };
        if !class_covered {
            return false;
        }
    }
    if let Some(earlier_semantic) = earlier.semantic_classes.as_deref() {
        let Some(later_semantic) = later.semantic_classes.as_deref() else {
            return false;
        };
        if !later_semantic
            .iter()
            .all(|slug| earlier_semantic.iter().any(|e| e == slug))
        {
            return false;
        }
    }
    true
}

/// Conservative multi-rule set-union occlusion check over finite structured axes
/// (`content-class`, `file-type`, and `match-shebang`) when earlier rules share a
/// subsuming path selector and carry no extra constraining modifiers.
pub(super) fn union_occludes(
    reachable: &[(usize, &PathPolicyEntry)],
    later: &PathPolicyEntry,
    catalog: &FileTypeCatalog,
) -> bool {
    let mut covered_text = false;
    let mut covered_binary = false;
    let mut union_file_types: Vec<String> = Vec::new();
    let mut union_shebangs: Vec<String> = Vec::new();

    for &(_, earlier) in reachable {
        if earlier.content_matcher.is_some()
            || earlier.semantic_classes.is_some()
            || !path_subsumes(earlier, later)
        {
            continue;
        }
        if let Some(class) = earlier.content_class
            && earlier.file_types.is_none()
            && earlier.match_shebang.is_none()
        {
            match class {
                ContentClass::Text => covered_text = true,
                ContentClass::Binary => covered_binary = true,
            }
        }
        if let Some(types) = earlier.file_types.as_deref()
            && earlier.match_shebang.is_none()
            && earlier.content_class.is_none()
        {
            union_file_types.extend(types.iter().cloned());
        }
        if let Some(shebangs) = earlier.match_shebang.as_deref()
            && earlier.file_types.is_none()
            && earlier.content_class.is_none()
        {
            union_shebangs.extend(shebangs.iter().cloned());
        }
    }

    if covered_text && covered_binary && later_requires_readable_head(later) {
        return true;
    }
    if !union_file_types.is_empty() && file_types_cover_later(&union_file_types, later, catalog) {
        return true;
    }
    if !union_shebangs.is_empty()
        && let Some(later_shebangs) = later.match_shebang.as_deref()
        && shebang_set_subsumes(&union_shebangs, later_shebangs)
    {
        return true;
    }
    false
}
