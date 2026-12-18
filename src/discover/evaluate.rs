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

//! Per-canon precondition verification, trigger intersection, workspace policy filtering,
//! and bipartite `inspect:` plane evaluation for `discover`.

use super::glob_matcher::{GlobPattern, scope_relative_path};
use super::workspace::WorkspaceSnapshot;
use crate::audit::apply_best_effort_unified_patch;
use crate::canon::{Canon, CanonScope, InspectToken};
use crate::caseload::{
    CaseloadIntake, FileArtifact, FileChangeStatus, PatchOmissionReason, WorkspaceState,
};
use crate::policy::{
    CompiledPathPolicyRule, FileExhibitContentProvider, MAX_BINARY_SNIFF_BYTES, PathPolicyTarget,
    PolicyAction, WorkspaceFileTypeRegistry, WorkspacePolicySet,
    compile_path_policy_entry_with_catalog, detect_nested_file_types_files,
    detect_nested_policy_files, evaluate_path_policy_chain_with_catalog,
};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io::Read as _;
use std::path::Path;

/// Maximum UTF-8 byte length scanned by `trigger-policy-chain` content riders (`SPEC.md` §4.2.3).
pub(crate) const MAX_TRIGGER_SCAN_BYTES: usize = 1_048_576;

pub(super) fn warn_nested_workspace_configs(existing_files: &BTreeSet<String>) {
    for nested_path in detect_nested_policy_files(existing_files) {
        tracing::warn!(
            path = %nested_path,
            "Ignoring nested `policy-chains.yaml` inside `.canons/` subdirectory; place workspace policy at `<scope>/.canons/policy-chains.yaml`"
        );
    }
    for nested_path in detect_nested_file_types_files(existing_files) {
        tracing::warn!(
            path = %nested_path.display(),
            "Ignoring nested `file-types.yaml` inside `.canons/` subdirectory; place scoped file types at `<scope>/.canons/file-types.yaml`"
        );
    }
}

pub(super) fn warn_unmatched_embedded_selectors(policy_set: &WorkspacePolicySet) {
    for diag in policy_set.unmatched_embedded_selectors() {
        tracing::warn!(
            path = %diag.policy_path,
            selector = %diag.selector,
            "{}",
            diag.message
        );
    }
}

pub(super) struct DiscoverEvalContext<'a> {
    pub(super) intake: &'a CaseloadIntake,
    pub(super) target_files: &'a [String],
    pub(super) target_file_tree: &'a BTreeSet<String>,
    pub(super) policy: Option<&'a WorkspacePolicySet>,
    pub(super) file_type_registry: &'a WorkspaceFileTypeRegistry,
    pub(super) workspace: &'a WorkspaceSnapshot,
    pub(super) workspace_root: Option<&'a Path>,
    pub(super) content_cache: HashMap<String, Option<String>>,
    pub(super) raw_head_cache: HashMap<String, Option<Vec<u8>>>,
}

impl<'a> DiscoverEvalContext<'a> {
    pub(super) fn load_scannable_content(&mut self, file: &str) -> Option<&str> {
        if !self.content_cache.contains_key(file) {
            let loaded = resolve_scannable_file_content(
                file,
                self.intake,
                self.workspace,
                self.workspace_root,
            );
            self.content_cache.insert(file.to_string(), loaded);
        }
        self.content_cache.get(file).and_then(Option::as_deref)
    }

    pub(super) fn load_raw_head(&mut self, file: &str) -> Option<&[u8]> {
        if !self.raw_head_cache.contains_key(file) {
            let loaded = if let Some(Some(cached)) = self.content_cache.get(file) {
                Some(truncate_head(cached.as_bytes()))
            } else {
                resolve_raw_file_head(file, self.intake, self.workspace, self.workspace_root)
            };
            self.raw_head_cache.insert(file.to_string(), loaded);
        }
        self.raw_head_cache.get(file).and_then(Option::as_deref)
    }
}

pub(super) struct EvaluatedCanonMatch {
    pub(super) matched_files: Vec<String>,
    pub(super) inspected_metadata: Vec<String>,
    pub(super) active_pr_title: bool,
    pub(super) active_pr_body: bool,
    pub(super) active_commit_messages: bool,
    pub(super) active_linked_issues: bool,
}

pub(super) fn evaluate_candidate_canon(
    canon_ref: &str,
    canon: &Canon,
    ctx: &mut DiscoverEvalContext<'_>,
) -> Option<EvaluatedCanonMatch> {
    let canon_scope = canon.scope.as_deref().map(|s| CanonScope(s.to_string()));

    let in_scope_targets: Vec<String> = ctx
        .target_files
        .iter()
        .filter(|f| scope_relative_path(f, canon_scope.as_ref()).is_some())
        .cloned()
        .collect();

    if canon_scope.is_some() && in_scope_targets.is_empty() {
        return None;
    }

    if !verify_exists_preconditions(canon, canon_scope.as_ref(), ctx.target_file_tree) {
        return None;
    }

    let matched_files: Vec<String> =
        match_canon_triggers(canon, canon_scope.as_ref(), &in_scope_targets, ctx)
            .into_iter()
            .filter(|file| {
                ctx.policy
                    .is_none_or(|p| p.allows_file_exhibit(canon_ref, canon, file))
            })
            .collect();

    let allow_unconditional = ctx
        .policy
        .is_none_or(|p| p.allows_unconditional(canon_ref, canon));
    if matched_files.is_empty() && !allow_unconditional {
        return None;
    }

    evaluate_bipartite_inspect(canon, ctx.intake, ctx.target_files, matched_files)
}

fn verify_exists_preconditions(
    canon: &Canon,
    canon_scope: Option<&CanonScope>,
    target_file_tree: &BTreeSet<String>,
) -> bool {
    if canon.exists.is_empty() {
        return true;
    }

    for pattern in &canon.exists {
        let Ok(glob) = GlobPattern::parse(pattern) else {
            return false;
        };
        let matched = target_file_tree.iter().any(|file| {
            let Some(rel_in_scope) = scope_relative_path(file, canon_scope) else {
                return false;
            };
            glob.is_match(file) || glob.is_match(&rel_in_scope)
        });
        if !matched {
            return false;
        }
    }
    true
}

struct DiscoverFileContentProvider<'a, 'b> {
    ctx: &'a mut DiscoverEvalContext<'b>,
    file: &'a str,
}

impl FileExhibitContentProvider for DiscoverFileContentProvider<'_, '_> {
    fn load_raw_head(&mut self) -> Option<Vec<u8>> {
        self.ctx.load_raw_head(self.file).map(<[u8]>::to_vec)
    }

    fn load_content(&mut self) -> Option<&str> {
        self.ctx.load_scannable_content(self.file)
    }
}

fn match_canon_triggers(
    canon: &Canon,
    canon_scope: Option<&CanonScope>,
    in_scope_targets: &[String],
    ctx: &mut DiscoverEvalContext<'_>,
) -> Vec<String> {
    let catalog = ctx.file_type_registry.catalog_for_canon(canon);
    let compiled_rules: Vec<CompiledPathPolicyRule> = canon
        .trigger_policy_chain
        .iter()
        .filter_map(|entry| compile_path_policy_entry_with_catalog(entry, catalog).ok())
        .collect();

    if compiled_rules.is_empty() {
        return Vec::new();
    }

    let mut matched = Vec::new();
    for file in in_scope_targets {
        let Some(rel_in_scope) = scope_relative_path(file, canon_scope) else {
            continue;
        };
        let mut provider = DiscoverFileContentProvider { ctx, file };
        let decision = evaluate_path_policy_chain_with_catalog(
            &compiled_rules,
            PathPolicyTarget {
                scope_rel_path: Path::new(&rel_in_scope),
                workspace_rel_path: Path::new(file),
            },
            catalog,
            &mut provider,
        );
        if decision == Some(PolicyAction::Allow) {
            matched.push(file.clone());
        }
    }
    matched
}

fn truncate_head(bytes: &[u8]) -> Vec<u8> {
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

fn resolve_raw_file_head(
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

fn resolve_scannable_file_content(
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
        return apply_best_effort_unified_patch("", None, file, patch)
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
                return apply_best_effort_unified_patch("", None, file, patch)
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
                apply_best_effort_unified_patch(&base_content, Some(base_path), file, patch)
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

fn evaluate_bipartite_inspect(
    canon: &Canon,
    intake: &CaseloadIntake,
    target_files: &[String],
    matched_files: Vec<String>,
) -> Option<EvaluatedCanonMatch> {
    let has_diff_match = !matched_files.is_empty();
    let has_pr_title = intake.pr_title.is_some();
    let has_pr_body = intake.pr_body.is_some();
    let has_commit_messages = intake
        .commit_messages
        .as_ref()
        .is_some_and(|v| !v.is_empty());
    let has_linked_issues = intake.linked_issues.as_ref().is_some_and(|v| !v.is_empty());

    let inspects_diff = canon.inspect.iter().any(|p| p.token == InspectToken::Diff);
    let has_explicit_triggers = canon
        .raw_frontmatter
        .as_ref()
        .is_some_and(|fm| fm.contains_key("trigger-policy-chain"));

    if !inspects_diff && has_explicit_triggers && !target_files.is_empty() && !has_diff_match {
        return None;
    }

    let retained_files = if inspects_diff {
        matched_files
    } else {
        Vec::new()
    };

    let mut inspected_metadata = Vec::new();
    let mut active_pr_title = false;
    let mut active_pr_body = false;
    let mut active_commit_messages = false;
    let mut active_linked_issues = false;

    for plane in &canon.inspect {
        let available = match plane.token {
            InspectToken::Diff => has_diff_match,
            InspectToken::PrTitle => has_pr_title,
            InspectToken::PrBody => has_pr_body,
            InspectToken::CommitMessages => has_commit_messages,
            InspectToken::LinkedIssues => has_linked_issues,
        };

        if !plane.optional && !available {
            return None;
        }

        if available && plane.token != InspectToken::Diff {
            inspected_metadata.push(plane.token.as_str().to_string());
            match plane.token {
                InspectToken::PrTitle => active_pr_title = true,
                InspectToken::PrBody => active_pr_body = true,
                InspectToken::CommitMessages => active_commit_messages = true,
                InspectToken::LinkedIssues => active_linked_issues = true,
                InspectToken::Diff => {}
            }
        }
    }

    if retained_files.is_empty() && inspected_metadata.is_empty() {
        return None;
    }

    Some(EvaluatedCanonMatch {
        matched_files: retained_files,
        inspected_metadata,
        active_pr_title,
        active_pr_body,
        active_commit_messages,
        active_linked_issues,
    })
}

#[cfg(test)]
mod tests {
    use super::MAX_TRIGGER_SCAN_BYTES;
    use crate::canon::ParseCanonOptions;
    use crate::caseload::{
        Caseload, CaseloadIntake, FileArtifact, FileChangeStatus, WorkspaceState,
    };
    use crate::discover::{DiscoverOptions, WorkspaceSnapshot, execute_discover};
    use std::collections::BTreeMap;

    #[test]
    fn discover_filters_by_match_str_and_match_regex_and_skips_non_scannable_files() {
        let mut ws = WorkspaceSnapshot::new()
            .with_file_content("src/app.ts", "export const x = 1;\n")
            .with_file_content("src/gen.ts", "// @generated\nexport const y = 2;\n")
            .with_file_content("bin/deploy", "#!/usr/bin/env bash\necho ok\n")
            .with_file_content("docs/note", "Intro\n#!/bin/bash\n")
            .with_file_content("bin/nul", "#!/bin/sh\0binary\n")
            .with_canon_markdown(
                "\
---
trigger-policy-chain:
  - deny: \"**/*.ts\"
    match-str: [\"@generated\", \"DO NOT EDIT\"]
  - allow: \"**/*.ts\"
---
Production TypeScript MUST avoid console.log.",
                &ParseCanonOptions::with_source_ref(".canons/ts-no-console.canon.md"),
            )
            .with_canon_markdown(
                "\
---
trigger-policy-chain:
  - allow: \"**/*.sh\"
  - allow: all
    match-regex: \"^#!/.*\\\\b(?:ba)?sh\\\\b\"
---
Shell scripts MUST set -euo pipefail.",
                &ParseCanonOptions::with_source_ref(".canons/shell-strict.canon.md"),
            );

        // Oversized file (> 1 MiB) is treated as non-matching.
        let mut oversized = String::from("#!/bin/bash\n");
        oversized.push_str(&"a".repeat(MAX_TRIGGER_SCAN_BYTES + 16));
        ws = ws.with_file_content("bin/huge", oversized);

        let mut diffs = BTreeMap::new();
        diffs.insert(
            "bin/deleted".to_string(),
            FileArtifact {
                path: "bin/deleted".to_string(),
                previous_path: None,
                status: FileChangeStatus::Deleted,
                lines_added: 0,
                lines_deleted: 1,
                patch: Some("@@ -1 +0,0 @@\n-#!/bin/bash\n".to_string()),
                patch_omission_reason: None,
                content: None,
                content_omission_reason: None,
            },
        );

        let disc = execute_discover(
            &DiscoverOptions {
                include_standard_canons: false,
                ..DiscoverOptions::default()
            },
            Caseload::new().with_intake(CaseloadIntake {
                target_paths: vec![
                    "src/app.ts".to_string(),
                    "src/gen.ts".to_string(),
                    "bin/deploy".to_string(),
                    "docs/note".to_string(),
                    "bin/nul".to_string(),
                    "bin/huge".to_string(),
                    "bin/deleted".to_string(),
                ],
                diffs,
                ..CaseloadIntake::default()
            }),
            &ws,
        )
        .expect("discover")
        .discovery
        .expect("discovery");

        assert_eq!(
            disc.triggers_join.get(".canons/ts-no-console.canon.md"),
            Some(&vec!["src/app.ts".to_string()])
        );
        assert_eq!(
            disc.triggers_join.get(".canons/shell-strict.canon.md"),
            Some(&vec!["bin/deploy".to_string()])
        );
    }

    #[test]
    fn discover_under_workspace_state_base_reconstructs_post_patch_content() {
        let ws = WorkspaceSnapshot::new()
            // Base version of src/mod.ts does NOT have @generated; the PR patch adds it.
            .with_file_content("src/mod.ts", "export const a = 1;\n")
            .with_canon_markdown(
                "\
---
trigger-policy-chain:
  - deny: \"**/*.ts\"
    match-str: \"@generated\"
  - allow: \"**/*.ts\"
---
Production TypeScript MUST avoid console.log.",
                &ParseCanonOptions::with_source_ref(".canons/ts-no-console.canon.md"),
            )
            .with_canon_markdown(
                "\
---
trigger-policy-chain:
  - allow: all
    match-regex: \"^#!/.*\\\\b(?:ba)?sh\\\\b\"
---
Shell scripts MUST set -euo pipefail.",
                &ParseCanonOptions::with_source_ref(".canons/shell-strict.canon.md"),
            );

        let mut diffs = BTreeMap::new();
        diffs.insert(
            "src/mod.ts".to_string(),
            FileArtifact {
                path: "src/mod.ts".to_string(),
                previous_path: None,
                status: FileChangeStatus::Modified,
                lines_added: 1,
                lines_deleted: 0,
                patch: Some("@@ -1 +1,2 @@\n+// @generated\n export const a = 1;\n".to_string()),
                patch_omission_reason: None,
                content: None,
                content_omission_reason: None,
            },
        );
        diffs.insert(
            "bin/new-script".to_string(),
            FileArtifact {
                path: "bin/new-script".to_string(),
                previous_path: None,
                status: FileChangeStatus::Added,
                lines_added: 2,
                lines_deleted: 0,
                patch: Some("@@ -0,0 +1,2 @@\n+#!/usr/bin/env bash\n+echo hi\n".to_string()),
                patch_omission_reason: None,
                content: None,
                content_omission_reason: None,
            },
        );

        let disc = execute_discover(
            &DiscoverOptions {
                include_standard_canons: false,
                ..DiscoverOptions::default()
            },
            Caseload::new().with_intake(CaseloadIntake {
                workspace_state: WorkspaceState::Base,
                diffs,
                ..CaseloadIntake::default()
            }),
            &ws,
        )
        .expect("discover")
        .discovery
        .expect("discovery");

        // src/mod.ts became @generated in post-patch overlay -> denied!
        assert!(
            !disc
                .triggers_join
                .contains_key(".canons/ts-no-console.canon.md")
        );
        // bin/new-script reconstructed from Added patch -> matched shebang!
        assert_eq!(
            disc.triggers_join.get(".canons/shell-strict.canon.md"),
            Some(&vec!["bin/new-script".to_string()])
        );
    }
}
