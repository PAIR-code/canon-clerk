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

//! Deterministic source-URL builders for built-in canons, workspace-local canons,
//! and PR head `CodeAnnotation` line deep links in GitHub Flavored Markdown reports.

use super::markdown::MarkdownRepoContext;
use crate::caseload::CodeAnnotation;
use reqwest::Url;

/// Default GitHub web host origin used when `GITHUB_SERVER_URL` is unset.
pub const DEFAULT_GITHUB_SERVER_URL: &str = "https://github.com";

/// Default base branch ref used when `GITHUB_BASE_REF` is unset or blank.
pub const DEFAULT_GITHUB_BASE_REF: &str = "main";

const BUILTIN_CANONS_REPO_URL: &str = "https://github.com/PAIR-code/canon-clerk/blob/main/canons";

fn is_safe_relative_repo_path(path: &str) -> bool {
    if path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || path.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return false;
    }
    path.split('/')
        .all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

fn append_segments(mut base: Url, segments: &[&str], fragment: Option<&str>) -> Option<String> {
    {
        let mut path = base.path_segments_mut().ok()?;
        path.pop_if_empty();
        for seg in segments {
            for part in seg.split('/') {
                path.push(part);
            }
        }
    }
    base.set_fragment(fragment);
    Some(base.into())
}

struct RepoBlobTarget<'a> {
    git_ref: &'a str,
    rel_path: &'a str,
    fragment: Option<&'a str>,
}

fn repo_blob_url(ctx: &MarkdownRepoContext, target: RepoBlobTarget<'_>) -> Option<String> {
    let repo = ctx.repository.trim().trim_matches('/');
    let (owner, name) = repo.split_once('/')?;
    if owner.is_empty() || name.is_empty() || name.contains('/') {
        return None;
    }
    if !is_safe_relative_repo_path(target.rel_path) {
        return None;
    }
    let effective_ref = target.git_ref.trim();
    if effective_ref.is_empty() {
        return None;
    }
    append_segments(
        ctx.server_url.clone(),
        &[owner, name, "blob", effective_ref, target.rel_path],
        target.fragment,
    )
}

pub(super) fn canon_source_url(
    canon_path: &str,
    repo_ctx: Option<&MarkdownRepoContext>,
) -> Option<String> {
    let trimmed = canon_path.trim();
    if let Some((realm, rest)) = trimmed
        .strip_prefix("standard:")
        .map(|r| ("standard", r))
        .or_else(|| trimmed.strip_prefix("extended:").map(|r| ("extended", r)))
    {
        let rel = rest.strip_suffix(".canon.md").unwrap_or(rest);
        if !is_safe_relative_repo_path(rel) {
            return None;
        }
        let base = Url::parse(BUILTIN_CANONS_REPO_URL).ok()?;
        let filename_rel = format!("{rel}.canon.md");
        return append_segments(base, &[realm, &filename_rel], None);
    }

    let ctx = repo_ctx?;
    let rel = trimmed.strip_prefix("./").unwrap_or(trimmed);
    let effective_ref = match ctx.base_ref.trim() {
        "" => DEFAULT_GITHUB_BASE_REF,
        non_empty => non_empty,
    };
    repo_blob_url(
        ctx,
        RepoBlobTarget {
            git_ref: effective_ref,
            rel_path: rel,
            fragment: None,
        },
    )
}

pub(super) fn annotation_source_url(
    ann: &CodeAnnotation,
    repo_ctx: Option<&MarkdownRepoContext>,
) -> Option<String> {
    let ctx = repo_ctx?;
    let head_sha = ctx
        .head_sha
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let rel = ann
        .path
        .trim()
        .strip_prefix("./")
        .unwrap_or(ann.path.trim());
    let fragment = if ann.start_line == ann.end_line {
        format!("L{}", ann.start_line)
    } else {
        format!("L{}-L{}", ann.start_line, ann.end_line)
    };
    repo_blob_url(
        ctx,
        RepoBlobTarget {
            git_ref: head_sha,
            rel_path: rel,
            fragment: Some(&fragment),
        },
    )
}

pub(super) fn format_canon_markdown_link(
    canon_path: &str,
    repo_ctx: Option<&MarkdownRepoContext>,
) -> String {
    match canon_source_url(canon_path, repo_ctx) {
        Some(url) => format!("[`{canon_path}`]({url})"),
        None => format!("`{canon_path}`"),
    }
}
