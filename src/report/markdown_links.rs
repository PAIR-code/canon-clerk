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
use std::fmt::Write as _;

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

fn percent_encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for (idx, seg) in path.split('/').enumerate() {
        if idx > 0 {
            out.push('/');
        }
        for byte in seg.bytes() {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
                out.push(byte as char);
            } else {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

pub(super) fn canon_source_url(
    canon_path: &str,
    repo_ctx: Option<&MarkdownRepoContext<'_>>,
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
        return Some(format!(
            "{BUILTIN_CANONS_REPO_URL}/{realm}/{}.canon.md",
            percent_encode_path(rel)
        ));
    }

    let ctx = repo_ctx?;
    let server = ctx.server_url.trim().trim_end_matches('/');
    let repo = ctx.repository.trim().trim_matches('/');
    if server.is_empty() || repo.is_empty() || !repo.contains('/') {
        return None;
    }
    let rel = trimmed.strip_prefix("./").unwrap_or(trimmed);
    if !is_safe_relative_repo_path(rel) {
        return None;
    }
    let base_ref = ctx.base_ref.trim();
    let effective_ref = if base_ref.is_empty() {
        "main"
    } else {
        base_ref
    };
    Some(format!(
        "{server}/{repo}/blob/{}/{}",
        percent_encode_path(effective_ref),
        percent_encode_path(rel)
    ))
}

pub(super) fn annotation_source_url(
    ann: &CodeAnnotation,
    repo_ctx: Option<&MarkdownRepoContext<'_>>,
) -> Option<String> {
    let ctx = repo_ctx?;
    let server = ctx.server_url.trim().trim_end_matches('/');
    let repo = ctx.repository.trim().trim_matches('/');
    let head_sha = ctx.head_sha.map(str::trim).filter(|s| !s.is_empty())?;
    if server.is_empty() || repo.is_empty() || !repo.contains('/') {
        return None;
    }
    let rel = ann
        .path
        .trim()
        .strip_prefix("./")
        .unwrap_or(ann.path.trim());
    if !is_safe_relative_repo_path(rel) {
        return None;
    }
    let fragment = if ann.start_line == ann.end_line {
        format!("L{}", ann.start_line)
    } else {
        format!("L{}-L{}", ann.start_line, ann.end_line)
    };
    Some(format!(
        "{server}/{repo}/blob/{}/{}#{fragment}",
        percent_encode_path(head_sha),
        percent_encode_path(rel)
    ))
}

pub(super) fn format_canon_markdown_link(
    canon_path: &str,
    repo_ctx: Option<&MarkdownRepoContext<'_>>,
) -> String {
    match canon_source_url(canon_path, repo_ctx) {
        Some(url) => format!("[`{canon_path}`]({url})"),
        None => format!("`{canon_path}`"),
    }
}
