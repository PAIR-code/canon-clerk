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

//! Candidate exhibit resolution and structured rendering for `admit` (`docs/architecture/nodes/admit.md` §4).

use super::chunking::{
    ChunkedBody, MAX_MICRO_EXHIBIT_CHARS, SnapshotChunkInput, partition_diff_lines,
    partition_snapshot_text,
};
use crate::canon::{Canon, CanonScope, InspectToken};
use crate::caseload::{
    CaseloadDiscovery, CaseloadIntake, DiscoveryMode, FileArtifact, LinkedIssueContext,
};
use crate::discover::{WorkspaceSnapshot, scope_relative_path};
use std::collections::BTreeSet;
use std::fmt::Write as _;

/// One rendered candidate exhibit chunk for discriminative `admit` screening.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RenderedExhibitChunk {
    /// Stable unique chunk identifier (`exhibit_id` for single-chunk exhibits;
    /// `"{exhibit_id}#chunk-{chunk_index}"` for multi-chunk exhibits).
    pub(super) chunk_key: String,
    /// Canonical exhibit identifier (`file_path` or metadata plane token).
    pub(super) exhibit_id: String,
    /// 1-based chunk index (`1..=total_chunks`).
    pub(super) chunk_index: usize,
    /// Total chunks generated for this exhibit (`>= 1`).
    pub(super) total_chunks: usize,
    /// Optional 1-based inclusive post-image line range `(start_line, end_line)`.
    pub(super) line_range: Option<(usize, usize)>,
    /// Rendered Markdown section ready for insertion into `DecisionRequest::state`.
    pub(super) rendered: String,
}

/// Returns `true` if `exhibit_id` names a reserved filing metadata plane rather than a file path.
pub(super) fn is_metadata_plane_id(exhibit_id: &str) -> bool {
    matches!(
        exhibit_id,
        "pr_title" | "pr_body" | "linked_issues" | "commit_messages"
    )
}

fn is_metadata_plane_present(plane: InspectToken, intake: &CaseloadIntake) -> bool {
    match plane {
        InspectToken::PrTitle => non_blank(intake.pr_title.as_deref()).is_some(),
        InspectToken::PrBody => non_blank(intake.pr_body.as_deref()).is_some(),
        InspectToken::CommitMessages => intake
            .commit_messages
            .as_ref()
            .is_some_and(|v| !v.is_empty()),
        InspectToken::LinkedIssues => intake.linked_issues.as_ref().is_some_and(|v| !v.is_empty()),
        InspectToken::FileText | InspectToken::Diff => false,
    }
}

fn is_metadata_id_present(exhibit_id: &str, intake: &CaseloadIntake) -> bool {
    match exhibit_id {
        "pr_title" => non_blank(intake.pr_title.as_deref()).is_some(),
        "pr_body" => non_blank(intake.pr_body.as_deref()).is_some(),
        "commit_messages" => intake
            .commit_messages
            .as_ref()
            .is_some_and(|v| !v.is_empty()),
        "linked_issues" => intake.linked_issues.as_ref().is_some_and(|v| !v.is_empty()),
        _ => false,
    }
}

/// Resolves the stably sorted candidate exhibit identifiers (repository-relative POSIX file paths
/// and present `inspect:` metadata plane tokens) for a single active case (`canon_ref`).
pub(super) fn resolve_case_candidate_exhibits(
    canon_ref: &str,
    canon: &Canon,
    intake: &CaseloadIntake,
    discovery: &CaseloadDiscovery,
) -> Vec<String> {
    if discovery.mode == DiscoveryMode::Triggered
        && let Some(joined) = discovery.triggers_join.get(canon_ref)
        && !joined.is_empty()
    {
        let mut unique = BTreeSet::new();
        for item in joined {
            if is_metadata_plane_id(item) {
                if is_metadata_id_present(item, intake) {
                    unique.insert(item.clone());
                }
            } else {
                unique.insert(item.clone());
            }
        }
        return unique.into_iter().collect();
    }

    let mut unique = BTreeSet::new();
    let canon_scope = canon.scope.as_deref().map(|s| CanonScope(s.to_string()));
    let inspects_file_text = canon
        .inspect
        .iter()
        .any(|p| p.token == InspectToken::FileText);
    let inspects_diff = canon.inspect.iter().any(|p| p.token == InspectToken::Diff);

    let file_candidates: Vec<&str> = if inspects_file_text && !discovery.target_files.is_empty() {
        discovery.target_files.iter().map(String::as_str).collect()
    } else if inspects_file_text || inspects_diff {
        intake.diffs.keys().map(String::as_str).collect()
    } else {
        Vec::new()
    };
    for file in file_candidates {
        if scope_relative_path(file, canon_scope.as_ref()).is_some() {
            unique.insert(file.to_string());
        }
    }

    for plane in &canon.inspect {
        if !plane.token.is_file_exhibit() && is_metadata_plane_present(plane.token, intake) {
            unique.insert(plane.token.as_str().to_string());
        }
    }

    unique.into_iter().collect()
}

/// Renders a single candidate exhibit (`file_path` or metadata plane) into one or more bounded
/// chunks for discriminative `admit` screening.
pub(super) fn render_candidate_exhibit_chunks(
    exhibit_id: &str,
    intake: &CaseloadIntake,
    workspace: &WorkspaceSnapshot,
    diff_head_lines: usize,
) -> Vec<RenderedExhibitChunk> {
    match exhibit_id {
        "pr_title" | "pr_body" | "commit_messages" | "linked_issues" => {
            let mut out = String::with_capacity(512);
            match exhibit_id {
                "pr_title" => append_pr_title_exhibit(&mut out, intake),
                "pr_body" => append_pr_body_exhibit(&mut out, intake),
                "commit_messages" => append_commit_messages_exhibit(&mut out, intake),
                "linked_issues" => append_linked_issues_exhibit(&mut out, intake),
                _ => unreachable!(),
            }
            vec![RenderedExhibitChunk {
                chunk_key: exhibit_id.to_string(),
                exhibit_id: exhibit_id.to_string(),
                chunk_index: 1,
                total_chunks: 1,
                line_range: None,
                rendered: out,
            }]
        }
        file_path => render_file_exhibit_chunks(file_path, intake, workspace, diff_head_lines),
    }
}

fn append_commit_messages_exhibit(out: &mut String, intake: &CaseloadIntake) {
    let _ = writeln!(
        out,
        "### Candidate Exhibit: `commit_messages` (Commit Messages Metadata)"
    );
    if let Some(commits) = intake.commit_messages.as_deref().filter(|v| !v.is_empty()) {
        crate::audit::metadata::append_commit_messages_block(
            out,
            commits,
            "",
            50,
            MAX_MICRO_EXHIBIT_CHARS,
        );
    }
    let _ = writeln!(out, "- Exact `file_path`: `commit_messages`\n");
}

fn append_pr_title_exhibit(out: &mut String, intake: &CaseloadIntake) {
    let _ = writeln!(
        out,
        "### Candidate Exhibit: `pr_title` (Pull Request Title Metadata)"
    );
    if let Some(title) = non_blank(intake.pr_title.as_deref()) {
        let _ = writeln!(out, "{title}");
    }
    let _ = writeln!(out, "- Exact `file_path`: `pr_title`\n");
}

fn append_pr_body_exhibit(out: &mut String, intake: &CaseloadIntake) {
    let _ = writeln!(
        out,
        "### Candidate Exhibit: `pr_body` (Pull Request Description Metadata)"
    );
    if let Some(body) = non_blank(intake.pr_body.as_deref()) {
        let bounded = truncate_chars(body, MAX_MICRO_EXHIBIT_CHARS, "metadata");
        let _ = writeln!(out, "{bounded}");
    }
    let _ = writeln!(out, "- Exact `file_path`: `pr_body`\n");
}

fn append_linked_issues_exhibit(out: &mut String, intake: &CaseloadIntake) {
    let _ = writeln!(
        out,
        "### Candidate Exhibit: `linked_issues` (Linked Issue Metadata)"
    );
    if let Some(issues) = intake.linked_issues.as_deref().filter(|v| !v.is_empty()) {
        append_linked_issue_items(out, issues);
    }
    let _ = writeln!(out, "- Exact `file_path`: `linked_issues`\n");
}

fn append_linked_issue_items(out: &mut String, issues: &[LinkedIssueContext]) {
    for issue in issues {
        let title = non_blank(issue.title.as_deref()).unwrap_or("(untitled)");
        let meta = format_linked_issue_metadata(issue);
        let _ = writeln!(out, "- Issue #{}: {title}{meta}", issue.number);
        if let Some(body) = non_blank(issue.body.as_deref()) {
            let bounded = truncate_chars(body, MAX_MICRO_EXHIBIT_CHARS / 2, "issue body");
            let _ = writeln!(out, "  {bounded}");
        }
    }
}

fn format_linked_issue_metadata(issue: &LinkedIssueContext) -> String {
    let mut parts = Vec::new();
    if let Some(author) = non_blank(issue.author.as_deref()) {
        parts.push(format!("author: @{author}"));
    }
    let labels: Vec<&str> = issue
        .labels
        .iter()
        .filter_map(|label| non_blank(Some(label.as_str())))
        .collect();
    if !labels.is_empty() {
        parts.push(format!("labels: {}", labels.join(", ")));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(" ({})", parts.join("; "))
    }
}

fn render_file_exhibit_chunks(
    file_path: &str,
    intake: &CaseloadIntake,
    workspace: &WorkspaceSnapshot,
    diff_head_lines: usize,
) -> Vec<RenderedExhibitChunk> {
    if let Some(artifact) = intake.diffs.get(file_path) {
        return render_diff_artifact_chunks(artifact, intake, workspace, diff_head_lines);
    }

    let descriptor = "Target Workspace File".to_string();
    if let Some(content) = workspace
        .file_contents
        .get(file_path)
        .and_then(|s| non_blank(Some(s.as_str())))
    {
        let bodies = partition_snapshot_text(SnapshotChunkInput {
            file_path,
            content,
            max_chars: MAX_MICRO_EXHIBIT_CHARS,
        });
        return build_rendered_chunks(
            ChunkRenderTarget {
                file_path,
                descriptor: &descriptor,
                fence_lang: "text",
            },
            bodies,
        );
    }

    let mut out = String::with_capacity(256);
    let _ = writeln!(out, "### Candidate Exhibit: `{file_path}` ({descriptor})");
    let _ = writeln!(out, "(Target file path materialized in workspace scope.)");
    let _ = writeln!(out, "- Exact `file_path`: `{file_path}`\n");
    vec![RenderedExhibitChunk {
        chunk_key: file_path.to_string(),
        exhibit_id: file_path.to_string(),
        chunk_index: 1,
        total_chunks: 1,
        line_range: None,
        rendered: out,
    }]
}

fn render_diff_artifact_chunks(
    artifact: &FileArtifact,
    intake: &CaseloadIntake,
    workspace: &WorkspaceSnapshot,
    diff_head_lines: usize,
) -> Vec<RenderedExhibitChunk> {
    let descriptor = match &artifact.previous_path {
        Some(prev) => format!(
            "{} from `{}`, +{} / -{}",
            artifact.status.as_str(),
            prev,
            artifact.lines_added,
            artifact.lines_deleted
        ),
        None => format!(
            "{}, +{} / -{}",
            artifact.status.as_str(),
            artifact.lines_added,
            artifact.lines_deleted
        ),
    };

    if non_blank(artifact.patch.as_deref()).is_some()
        && let Some((true, lines)) = crate::audit::extract_file_exhibit_lines(
            &artifact.path,
            intake,
            workspace,
            diff_head_lines,
        )
    {
        let bodies = partition_diff_lines(&lines, MAX_MICRO_EXHIBIT_CHARS);
        return build_rendered_chunks(
            ChunkRenderTarget {
                file_path: &artifact.path,
                descriptor: &descriptor,
                fence_lang: "diff",
            },
            bodies,
        );
    }

    if let Some(content) = non_blank(artifact.content.as_deref()).or_else(|| {
        workspace
            .file_contents
            .get(&artifact.path)
            .and_then(|s| non_blank(Some(s.as_str())))
    }) {
        let bodies = partition_snapshot_text(SnapshotChunkInput {
            file_path: &artifact.path,
            content,
            max_chars: MAX_MICRO_EXHIBIT_CHARS,
        });
        return build_rendered_chunks(
            ChunkRenderTarget {
                file_path: &artifact.path,
                descriptor: &descriptor,
                fence_lang: "text",
            },
            bodies,
        );
    }

    let mut out = String::with_capacity(256);
    let _ = writeln!(
        out,
        "### Candidate Exhibit: `{}` ({descriptor})",
        artifact.path
    );
    if let Some(reason) = artifact.patch_omission_reason {
        let _ = writeln!(out, "(Diff patch omitted: {:?})", reason);
    }
    let _ = writeln!(out, "- Exact `file_path`: `{}`\n", artifact.path);
    vec![RenderedExhibitChunk {
        chunk_key: artifact.path.clone(),
        exhibit_id: artifact.path.clone(),
        chunk_index: 1,
        total_chunks: 1,
        line_range: None,
        rendered: out,
    }]
}

/// Named-field metadata identifying how a file exhibit's chunks are titled and fenced.
#[derive(Debug, Clone, Copy)]
struct ChunkRenderTarget<'a> {
    file_path: &'a str,
    descriptor: &'a str,
    fence_lang: &'a str,
}

/// Typed 1-based chunk provenance coordinates used for section labels and `Noul` questions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ChunkPosition {
    pub(super) index: usize,
    pub(super) total: usize,
    pub(super) line_range: Option<(usize, usize)>,
}

impl ChunkPosition {
    pub(super) fn format_qualifier(self) -> String {
        match self.line_range {
            Some((start, end)) => format!("chunk {}/{}, L{start}-L{end}", self.index, self.total),
            None => format!("chunk {}/{}", self.index, self.total),
        }
    }
}

fn build_rendered_chunks(
    target: ChunkRenderTarget<'_>,
    bodies: Vec<ChunkedBody>,
) -> Vec<RenderedExhibitChunk> {
    let ChunkRenderTarget {
        file_path,
        descriptor,
        fence_lang,
    } = target;
    let total_chunks = bodies.len().max(1);
    bodies
        .into_iter()
        .enumerate()
        .map(|(idx, body)| {
            let chunk_index = idx + 1;
            let pos = ChunkPosition {
                index: chunk_index,
                total: total_chunks,
                line_range: body.line_range,
            };
            let chunk_key = if total_chunks == 1 {
                file_path.to_string()
            } else {
                format!("{file_path}#chunk-{chunk_index}")
            };
            let mut out = String::with_capacity(body.content.len() + 160);
            if total_chunks == 1 {
                let _ = writeln!(out, "### Candidate Exhibit: `{file_path}` ({descriptor})");
            } else {
                let qualifier = pos.format_qualifier();
                let _ = writeln!(
                    out,
                    "### Candidate Exhibit: `{file_path}` [{qualifier}] ({descriptor})"
                );
            }
            let _ = writeln!(out, "```{fence_lang}\n{}\n```", body.content);
            if total_chunks == 1 {
                let _ = writeln!(out, "- Exact `file_path`: `{file_path}`\n");
            } else {
                let qualifier = pos.format_qualifier();
                let _ = writeln!(out, "- Exact `file_path`: `{file_path}` ({qualifier})\n");
            }
            RenderedExhibitChunk {
                chunk_key,
                exhibit_id: file_path.to_string(),
                chunk_index,
                total_chunks,
                line_range: body.line_range,
                rendered: out,
            }
        })
        .collect()
}

pub(super) fn non_blank(text: Option<&str>) -> Option<&str> {
    text.map(str::trim).filter(|s| !s.is_empty())
}

pub(super) fn truncate_chars(text: &str, max_chars: usize, label: &str) -> String {
    let mut char_indices = text.char_indices();
    match char_indices.nth(max_chars) {
        Some((byte_idx, _)) => format!(
            "{}\n... [{label} truncated for micro screening]",
            &text[..byte_idx]
        ),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod exhibit_rendering {
        use super::*;

        #[test]
        fn test_linked_issues_candidate_exhibit_renders_author_and_labels() {
            let intake = CaseloadIntake {
                linked_issues: Some(vec![LinkedIssueContext {
                    number: 383,
                    title: Some("Ingest linked_issues".to_string()),
                    author: Some("jimbojw".to_string()),
                    labels: vec!["type: feat".to_string()],
                    body: Some("Body text".to_string()),
                    url: None,
                }]),
                ..CaseloadIntake::default()
            };
            let chunks = render_candidate_exhibit_chunks(
                "linked_issues",
                &intake,
                &WorkspaceSnapshot::default(),
                crate::spans::DEFAULT_DIFF_HEAD_LINES,
            );
            assert_eq!(chunks.len(), 1);
            let out = &chunks[0].rendered;
            assert!(out.contains(
                "- Issue #383: Ingest linked_issues (author: @jimbojw; labels: type: feat)"
            ));
            assert!(out.contains("Body text"));
        }

        #[test]
        fn test_commit_messages_candidate_exhibit_renders_sha_and_message() {
            let intake = CaseloadIntake {
                commit_messages: Some(vec![crate::caseload::CommitMessageContext {
                    sha: Some("deadbeef1234".to_string()),
                    message: "feat(cli): support commit_messages".to_string(),
                }]),
                ..CaseloadIntake::default()
            };
            let chunks = render_candidate_exhibit_chunks(
                "commit_messages",
                &intake,
                &WorkspaceSnapshot::default(),
                crate::spans::DEFAULT_DIFF_HEAD_LINES,
            );
            assert_eq!(chunks.len(), 1);
            let rendered = &chunks[0].rendered;
            assert!(rendered.contains("### Candidate Exhibit: `commit_messages`"));
            assert!(rendered.contains("1. [deadbee] feat(cli): support commit_messages"));
            assert!(rendered.contains("- Exact `file_path`: `commit_messages`"));
        }

        #[test]
        fn test_admit_diff_exhibit_expands_head_context_and_respects_zero_disable() {
            let mut diffs = std::collections::BTreeMap::new();
            diffs.insert(
                "canons/standard/example.canon.md".to_string(),
                FileArtifact {
                    path: "canons/standard/example.canon.md".to_string(),
                    status: crate::caseload::FileChangeStatus::Modified,
                    previous_path: None,
                    lines_added: 1,
                    lines_deleted: 1,
                    patch: Some("@@ -4,3 +4,3 @@\n line 4\n-old 5\n+new 5\n line 6".to_string()),
                    patch_omission_reason: None,
                    content: None,
                    content_omission_reason: None,
                },
            );
            let intake = CaseloadIntake {
                diffs,
                ..CaseloadIntake::default()
            };
            let ws = WorkspaceSnapshot::new().with_file_content(
            "canons/standard/example.canon.md",
            "---\ntrigger-policy-chain:\n  - allow: \"**/*.md\"\nline 4\nnew 5\nline 6\n\nRationale: keep me visible.\n",
        );

            let expanded_chunks = render_candidate_exhibit_chunks(
                "canons/standard/example.canon.md",
                &intake,
                &ws,
                crate::spans::DEFAULT_DIFF_HEAD_LINES,
            );
            assert_eq!(expanded_chunks.len(), 1);
            let expanded = &expanded_chunks[0].rendered;
            assert!(expanded.contains("    1 | ---"));
            assert!(expanded.contains("+   5 | new 5"));
            assert!(expanded.contains("    8 | Rationale: keep me visible."));

            let disabled_chunks = render_candidate_exhibit_chunks(
                "canons/standard/example.canon.md",
                &intake,
                &ws,
                0,
            );
            assert_eq!(disabled_chunks.len(), 1);
            let disabled = &disabled_chunks[0].rendered;
            assert!(!disabled.contains("    1 | ---"));
            assert!(!disabled.contains("Rationale: keep me visible."));
            assert!(disabled.contains("+   5 | new 5"));
        }
    }

    mod candidate_resolution {
        use super::*;

        #[test]
        fn test_all_canons_candidate_exhibit_resolution_respects_file_text_vs_diff() {
            let mut diffs = std::collections::BTreeMap::new();
            diffs.insert(
                "src/changed.rs".to_string(),
                FileArtifact {
                    path: "src/changed.rs".to_string(),
                    status: crate::caseload::FileChangeStatus::Modified,
                    previous_path: None,
                    lines_added: 1,
                    lines_deleted: 0,
                    patch: Some("@@ -1,1 +1,1 @@\n-old\n+new".to_string()),
                    patch_omission_reason: None,
                    content: None,
                    content_omission_reason: None,
                },
            );
            let mixed_intake = CaseloadIntake {
                diffs,
                target_paths: vec!["src/static.rs".to_string()],
                ..CaseloadIntake::default()
            };
            let discovery = CaseloadDiscovery {
                mode: DiscoveryMode::AllCanons,
                target_files: vec!["src/changed.rs".to_string(), "src/static.rs".to_string()],
                ..CaseloadDiscovery::default()
            };

            let file_text_canon = crate::canon::parse_canon(
                "---\ninspect:\n  - file_text\n---\nStatic rule MUST hold.\n",
                &crate::canon::ParseCanonOptions::with_source_ref(".canons/static.canon.md"),
            )
            .unwrap();
            let diff_canon = crate::canon::parse_canon(
                "---\ninspect:\n  - diff\n---\nDelta rule MUST hold.\n",
                &crate::canon::ParseCanonOptions::with_source_ref(".canons/delta.canon.md"),
            )
            .unwrap();

            assert_eq!(
                resolve_case_candidate_exhibits(
                    ".canons/static.canon.md",
                    &file_text_canon,
                    &mixed_intake,
                    &discovery,
                ),
                vec!["src/changed.rs".to_string(), "src/static.rs".to_string()]
            );
            assert_eq!(
                resolve_case_candidate_exhibits(
                    ".canons/delta.canon.md",
                    &diff_canon,
                    &mixed_intake,
                    &discovery,
                ),
                vec!["src/changed.rs".to_string()]
            );
        }
    }
}
