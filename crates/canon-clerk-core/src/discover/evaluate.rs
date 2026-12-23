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

#[cfg(test)]
use super::content::MAX_TRIGGER_SCAN_BYTES;
use super::content::{resolve_raw_file_head, resolve_scannable_file_content, truncate_head};
use super::glob_matcher::{GlobPattern, scope_relative_path};
use super::workspace::WorkspaceSnapshot;
use crate::canon::{Canon, CanonScope, InspectToken};
use crate::caseload::CaseloadIntake;
use crate::policy::{
    CompiledPathPolicyRule, FileExhibitContentProvider, PathPolicyTarget, TriggerEvalOutcome,
    WorkspaceFileTypeRegistry, WorkspacePolicySet, WorkspaceSemanticClassRegistry,
    compile_path_policy_entry_with_catalogs, detect_nested_file_types_files,
    detect_nested_policy_files, detect_nested_semantic_classes_files,
    evaluate_trigger_policy_chain_deferred,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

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
    for nested_path in detect_nested_semantic_classes_files(existing_files) {
        tracing::warn!(
            path = %nested_path.display(),
            "Ignoring nested `semantic-classes.yaml` inside `.canons/` subdirectory; place scoped semantic classes at `<scope>/.canons/semantic-classes.yaml`"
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
    pub(super) semantic_class_registry: &'a WorkspaceSemanticClassRegistry,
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
    pub(super) pending_semantic_classes: BTreeMap<String, Vec<String>>,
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

    let (raw_matched, raw_pending) =
        match_canon_triggers(canon, canon_scope.as_ref(), &in_scope_targets, ctx);

    let matched_files: Vec<String> = raw_matched
        .into_iter()
        .filter(|file| {
            ctx.policy
                .is_none_or(|p| p.allows_file_exhibit(canon_ref, canon, file))
        })
        .collect();
    let matched_set: BTreeSet<&str> = matched_files.iter().map(String::as_str).collect();
    let pending_semantic_classes: BTreeMap<String, Vec<String>> = raw_pending
        .into_iter()
        .filter(|(file, _)| matched_set.contains(file.as_str()))
        .collect();

    let allow_unconditional = ctx
        .policy
        .is_none_or(|p| p.allows_unconditional(canon_ref, canon));
    if matched_files.is_empty() && !allow_unconditional {
        return None;
    }

    let mut result =
        evaluate_bipartite_inspect(canon, ctx.intake, ctx.target_files, matched_files)?;
    let retained_set: BTreeSet<&str> = result.matched_files.iter().map(String::as_str).collect();
    result.pending_semantic_classes = pending_semantic_classes
        .into_iter()
        .filter(|(file, _)| retained_set.contains(file.as_str()))
        .collect();
    Some(result)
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
) -> (Vec<String>, BTreeMap<String, Vec<String>>) {
    let catalog = ctx.file_type_registry.catalog_for_canon(canon);
    let semantic_catalog = ctx.semantic_class_registry.catalog_for_canon(canon);
    let compiled_rules: Vec<CompiledPathPolicyRule> = canon
        .trigger_policy_chain
        .iter()
        .filter_map(|entry| {
            compile_path_policy_entry_with_catalogs(entry, catalog, semantic_catalog).ok()
        })
        .collect();

    if compiled_rules.is_empty() {
        return (Vec::new(), BTreeMap::new());
    }

    let mut matched = Vec::new();
    let mut pending = BTreeMap::new();
    for file in in_scope_targets {
        let Some(rel_in_scope) = scope_relative_path(file, canon_scope) else {
            continue;
        };
        let mut provider = DiscoverFileContentProvider { ctx, file };
        match evaluate_trigger_policy_chain_deferred(
            &compiled_rules,
            PathPolicyTarget {
                scope_rel_path: Path::new(&rel_in_scope),
                workspace_rel_path: Path::new(file),
            },
            catalog,
            &mut provider,
        ) {
            TriggerEvalOutcome::Allow => {
                matched.push(file.clone());
            }
            TriggerEvalOutcome::PendingSemantic(slugs) => {
                matched.push(file.clone());
                pending.insert(file.clone(), slugs.into_iter().collect());
            }
            TriggerEvalOutcome::Deny => {}
        }
    }
    (matched, pending)
}

fn evaluate_bipartite_inspect(
    canon: &Canon,
    intake: &CaseloadIntake,
    target_files: &[String],
    matched_files: Vec<String>,
) -> Option<EvaluatedCanonMatch> {
    let has_file_text_match = !matched_files.is_empty();
    let matched_diff_files: Vec<String> = matched_files
        .iter()
        .filter(|file| intake.diffs.contains_key(file.as_str()))
        .cloned()
        .collect();
    let has_diff_match = !matched_diff_files.is_empty();
    let has_pr_title = intake.pr_title.is_some();
    let has_pr_body = intake.pr_body.is_some();
    let has_commit_messages = intake
        .commit_messages
        .as_ref()
        .is_some_and(|v| !v.is_empty());
    let has_linked_issues = intake.linked_issues.as_ref().is_some_and(|v| !v.is_empty());

    let inspects_file_text = canon
        .inspect
        .iter()
        .any(|p| p.token == InspectToken::FileText);
    let inspects_diff = canon.inspect.iter().any(|p| p.token == InspectToken::Diff);
    let inspects_any_file = inspects_file_text || inspects_diff;
    let has_explicit_triggers = canon
        .raw_frontmatter
        .as_ref()
        .is_some_and(|fm| fm.contains_key("trigger-policy-chain"));

    if !inspects_any_file
        && has_explicit_triggers
        && !target_files.is_empty()
        && !has_file_text_match
    {
        return None;
    }

    let retained_files = if inspects_file_text {
        matched_files
    } else if inspects_diff {
        matched_diff_files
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
            InspectToken::FileText => has_file_text_match,
            InspectToken::Diff => has_diff_match,
            InspectToken::PrTitle => has_pr_title,
            InspectToken::PrBody => has_pr_body,
            InspectToken::CommitMessages => has_commit_messages,
            InspectToken::LinkedIssues => has_linked_issues,
        };

        if !plane.optional && !available {
            return None;
        }

        if available && !plane.token.is_file_exhibit() {
            inspected_metadata.push(plane.token.as_str().to_string());
            match plane.token {
                InspectToken::PrTitle => active_pr_title = true,
                InspectToken::PrBody => active_pr_body = true,
                InspectToken::CommitMessages => active_commit_messages = true,
                InspectToken::LinkedIssues => active_linked_issues = true,
                InspectToken::FileText | InspectToken::Diff => {}
            }
        }
    }

    if retained_files.is_empty() && inspected_metadata.is_empty() {
        return None;
    }

    Some(EvaluatedCanonMatch {
        matched_files: retained_files,
        pending_semantic_classes: BTreeMap::new(),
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
