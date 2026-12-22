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

//! Post-patch raw-head and scannable UTF-8 file content loaders shared by `discover` and `classify`.

use super::workspace::WorkspaceSnapshot;
use crate::caseload::{
    CaseloadIntake, FileArtifact, FileChangeStatus, PatchOmissionReason, WorkspaceState,
};
use crate::intake::{UnifiedPatchInput, apply_best_effort_unified_patch};
use crate::policy::MAX_BINARY_SNIFF_BYTES;
use std::fs;
use std::io::Read as _;
use std::path::Path;

/// Maximum UTF-8 byte length scanned by `trigger-policy-chain` content riders (`SPEC.md` §4.2.3).
pub(crate) const MAX_TRIGGER_SCAN_BYTES: usize = 1_048_576;

pub(super) fn truncate_head(bytes: &[u8]) -> Vec<u8> {
    let end = bytes.len().min(MAX_BINARY_SNIFF_BYTES);
    bytes[..end].to_vec()
}

fn read_disk_raw_head(root: &Path, rel_path: &str) -> Option<Vec<u8>> {
    let full_path = root.join(rel_path);
    let meta = fs::metadata(&full_path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let file = fs::File::open(&full_path).ok()?;
    let mut buf = Vec::with_capacity(MAX_BINARY_SNIFF_BYTES.min(meta.len() as usize));
    file.take(MAX_BINARY_SNIFF_BYTES as u64)
        .read_to_end(&mut buf)
        .ok()?;
    Some(buf)
}

fn read_snapshot_or_disk_head(
    rel_path: &str,
    workspace: &WorkspaceSnapshot,
    workspace_root: Option<&Path>,
) -> Option<Vec<u8>> {
    if let Some(in_mem) = workspace.file_contents.get(rel_path) {
        return Some(truncate_head(in_mem.as_bytes()));
    }
    workspace_root.and_then(|root| read_disk_raw_head(root, rel_path))
}

/// Resolves up to the bounded raw header bytes of `file` (normalized UTF-8 POSIX workspace path)
/// for file-type and content-rider matching, using `intake` overlays, `workspace` snapshots, and
/// optionally `workspace_root` on disk (omitting `workspace_root` restricts resolution to in-memory
/// `intake` and `workspace` data).
///
/// Returns `None` if the file is deleted, absent from both memory and disk, or unreadable.
pub fn resolve_raw_file_head(
    file: &str,
    intake: &CaseloadIntake,
    workspace: &WorkspaceSnapshot,
    workspace_root: Option<&Path>,
) -> Option<Vec<u8>> {
    let Some(artifact) = intake.diffs.get(file) else {
        return read_snapshot_or_disk_head(file, workspace, workspace_root);
    };
    if artifact.status == FileChangeStatus::Deleted {
        return None;
    }
    if let Some(content) = artifact.content.as_deref() {
        return Some(truncate_head(content.as_bytes()));
    }
    match intake.workspace_state {
        WorkspaceState::Head => {
            if let Some(head) = read_snapshot_or_disk_head(file, workspace, workspace_root) {
                return Some(head);
            }
            resolve_head_artifact(file, artifact, workspace, workspace_root)
                .map(|s| truncate_head(s.as_bytes()))
        }
        WorkspaceState::Base => resolve_base_artifact(file, artifact, workspace, workspace_root)
            .map(|s| truncate_head(s.as_bytes()))
            .or_else(|| {
                if artifact.status == FileChangeStatus::Unchanged {
                    read_snapshot_or_disk_head(file, workspace, workspace_root)
                } else {
                    None
                }
            }),
    }
}

fn accept_scannable(content: &str) -> Option<String> {
    if content.len() > MAX_TRIGGER_SCAN_BYTES || content.contains('\0') {
        None
    } else {
        Some(content.to_string())
    }
}

fn read_disk_scannable(root: &Path, rel_path: &str) -> Option<String> {
    let full_path = root.join(rel_path);
    let meta = fs::metadata(&full_path).ok()?;
    if !meta.is_file() || meta.len() > MAX_TRIGGER_SCAN_BYTES as u64 {
        return None;
    }
    let content = fs::read_to_string(&full_path).ok()?;
    accept_scannable(&content)
}

fn read_snapshot_or_disk(
    rel_path: &str,
    workspace: &WorkspaceSnapshot,
    workspace_root: Option<&Path>,
) -> Option<String> {
    if let Some(in_mem) = workspace.file_contents.get(rel_path) {
        return accept_scannable(in_mem);
    }
    workspace_root.and_then(|root| read_disk_scannable(root, rel_path))
}

/// Resolves bounded UTF-8 scannable content of `file` (normalized UTF-8 POSIX workspace path) for
/// trigger-policy evaluation and semantic classification, consulting `intake` overlays, `workspace`
/// snapshots, and optionally `workspace_root` on disk (omitting `workspace_root` restricts
/// resolution to in-memory data).
///
/// Returns `None` if the file is deleted, binary (contains NUL bytes or invalid UTF-8), exceeds
/// the scannable size ceiling, or is missing/unreadable.
pub fn resolve_scannable_file_content(
    file: &str,
    intake: &CaseloadIntake,
    workspace: &WorkspaceSnapshot,
    workspace_root: Option<&Path>,
) -> Option<String> {
    let Some(artifact) = intake.diffs.get(file) else {
        return read_snapshot_or_disk(file, workspace, workspace_root);
    };

    if artifact.status == FileChangeStatus::Deleted {
        return None;
    }

    if let Some(content) = artifact.content.as_deref() {
        return accept_scannable(content);
    }

    match intake.workspace_state {
        WorkspaceState::Head => resolve_head_artifact(file, artifact, workspace, workspace_root),
        WorkspaceState::Base => resolve_base_artifact(file, artifact, workspace, workspace_root),
    }
}

fn resolve_head_artifact(
    file: &str,
    artifact: &FileArtifact,
    workspace: &WorkspaceSnapshot,
    workspace_root: Option<&Path>,
) -> Option<String> {
    if let Some(content) = read_snapshot_or_disk(file, workspace, workspace_root) {
        return Some(content);
    }
    if artifact.status == FileChangeStatus::Added
        && let Some(patch) = artifact.patch.as_deref()
    {
        return apply_best_effort_unified_patch(UnifiedPatchInput {
            base_content: "",
            old_path: None,
            new_path: file,
            raw_hunks: patch,
        })
        .and_then(|s| accept_scannable(&s));
    }
    None
}

fn resolve_base_artifact(
    file: &str,
    artifact: &FileArtifact,
    workspace: &WorkspaceSnapshot,
    workspace_root: Option<&Path>,
) -> Option<String> {
    if workspace.applied_base_diffs.contains(file) {
        return workspace
            .file_contents
            .get(file)
            .and_then(|s| accept_scannable(s));
    }

    match artifact.status {
        FileChangeStatus::Added => {
            if let Some(patch) = artifact.patch.as_deref() {
                return apply_best_effort_unified_patch(UnifiedPatchInput {
                    base_content: "",
                    old_path: None,
                    new_path: file,
                    raw_hunks: patch,
                })
                .and_then(|s| accept_scannable(&s));
            }
            if artifact.patch_omission_reason == Some(PatchOmissionReason::Unchanged) {
                return Some(String::new());
            }
            None
        }
        FileChangeStatus::Modified | FileChangeStatus::Renamed | FileChangeStatus::Copied => {
            let base_path = match artifact.status {
                FileChangeStatus::Renamed | FileChangeStatus::Copied => {
                    artifact.previous_path.as_deref().unwrap_or(file)
                }
                _ => file,
            };
            let base_content = if !workspace.applied_base_diffs.contains(base_path)
                && let Some(in_mem) = workspace.file_contents.get(base_path)
            {
                accept_scannable(in_mem)
            } else {
                workspace_root.and_then(|root| read_disk_scannable(root, base_path))
            }?;
            if let Some(patch) = artifact.patch.as_deref() {
                apply_best_effort_unified_patch(UnifiedPatchInput {
                    base_content: &base_content,
                    old_path: Some(base_path),
                    new_path: file,
                    raw_hunks: patch,
                })
                .and_then(|s| accept_scannable(&s))
            } else if artifact.patch_omission_reason == Some(PatchOmissionReason::Unchanged) {
                Some(base_content)
            } else {
                None
            }
        }
        FileChangeStatus::Unchanged => read_snapshot_or_disk(file, workspace, workspace_root),
        FileChangeStatus::Deleted => None,
    }
}
