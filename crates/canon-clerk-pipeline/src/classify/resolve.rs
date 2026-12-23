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

//! Deterministic pipeline projection resolver folding raw `classify` scores against
//! deferred `trigger-policy-chain:` `semantic-class:` rules (`docs/architecture/nodes/classify.md` §4).

use crate::canon::{Canon, CanonScope, InspectToken, ParseCanonOptions, parse_canon};
use crate::caseload::{ActiveExhibits, CaseloadDiscovery, CaseloadIntake};
use crate::discover::glob_matcher::scope_relative_path;
use crate::discover::{WorkspaceSnapshot, resolve_raw_file_head, resolve_scannable_file_content};
use crate::embedded::{find_extended_canon, find_standard_canon};
use crate::policy::{
    CompiledPathPolicyRule, FileExhibitContentProvider, PathPolicyTarget, PolicyAction,
    WorkspaceFileTypeRegistry, WorkspaceSemanticClassRegistry,
    compile_path_policy_entry_with_catalogs, evaluate_trigger_policy_chain_with_semantic_scores,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const METADATA_PLANES: [&str; 4] = ["pr_title", "pr_body", "commit_messages", "linked_issues"];

pub(super) struct ResolvedPipelineProjection {
    pub(super) candidate_canons: Vec<String>,
    pub(super) active_exhibits: ActiveExhibits,
    pub(super) triggers_join: BTreeMap<String, Vec<String>>,
}

#[derive(Default)]
struct ProjectionAccumulator {
    candidate_canons: Vec<String>,
    active_files: BTreeSet<String>,
    active_pr_title: bool,
    active_pr_body: bool,
    active_commit_messages: bool,
    active_linked_issues: bool,
    triggers_join: BTreeMap<String, Vec<String>>,
}

impl ProjectionAccumulator {
    fn retain_canon(&mut self, canon_ref: &str, join_items: Vec<String>) {
        self.candidate_canons.push(canon_ref.to_string());
        for item in &join_items {
            match item.as_str() {
                "pr_title" => self.active_pr_title = true,
                "pr_body" => self.active_pr_body = true,
                "commit_messages" => self.active_commit_messages = true,
                "linked_issues" => self.active_linked_issues = true,
                _ => {
                    self.active_files.insert(item.clone());
                }
            }
        }
        self.triggers_join.insert(canon_ref.to_string(), join_items);
    }

    fn finish(self) -> ResolvedPipelineProjection {
        ResolvedPipelineProjection {
            candidate_canons: self.candidate_canons,
            active_exhibits: ActiveExhibits {
                files: self.active_files.into_iter().collect(),
                pr_title: self.active_pr_title.then_some(true),
                pr_body: self.active_pr_body.then_some(true),
                commit_messages: self.active_commit_messages.then_some(true),
                linked_issues: self.active_linked_issues.then_some(true),
            },
            triggers_join: self.triggers_join,
        }
    }
}

struct ClassifyContentProvider<'a> {
    file: &'a str,
    intake: &'a CaseloadIntake,
    workspace: &'a WorkspaceSnapshot,
    workspace_root: Option<&'a Path>,
    cached_content: Option<Option<String>>,
}

impl FileExhibitContentProvider for ClassifyContentProvider<'_> {
    fn load_raw_head(&mut self) -> Option<Vec<u8>> {
        resolve_raw_file_head(self.file, self.intake, self.workspace, self.workspace_root)
    }

    fn load_content(&mut self) -> Option<&str> {
        self.cached_content
            .get_or_insert_with(|| {
                resolve_scannable_file_content(
                    self.file,
                    self.intake,
                    self.workspace,
                    self.workspace_root,
                )
            })
            .as_deref()
    }
}

struct ResolveEnv<'a> {
    intake: &'a CaseloadIntake,
    discovery: &'a CaseloadDiscovery,
    workspace: &'a WorkspaceSnapshot,
    workspace_root: Option<&'a Path>,
    registry: &'a WorkspaceFileTypeRegistry,
    semantic_registry: &'a WorkspaceSemanticClassRegistry,
    scores: &'a BTreeMap<String, BTreeMap<String, f64>>,
    threshold: f64,
}

fn load_canon_for_ref(
    canon_ref: &str,
    discovery: &CaseloadDiscovery,
    workspace: &WorkspaceSnapshot,
) -> Option<Canon> {
    if let Some(canon) = workspace.canons.get(canon_ref) {
        return Some(canon.clone());
    }
    if let Some(raw) = discovery.inline_canons.get(canon_ref) {
        let opts = ParseCanonOptions::with_source_ref(canon_ref.to_string());
        return parse_canon(raw, &opts).ok();
    }
    if let Some(embedded) =
        find_standard_canon(canon_ref).or_else(|| find_extended_canon(canon_ref))
    {
        let opts = ParseCanonOptions::with_source_ref(embedded.source_ref.to_string());
        return parse_canon(embedded.raw_markdown, &opts).ok();
    }
    None
}

fn required_file_planes_satisfied(
    canon: &Canon,
    surviving_files: &[String],
    intake: &CaseloadIntake,
) -> bool {
    let requires_file_text = canon
        .inspect
        .iter()
        .any(|plane| plane.token == InspectToken::FileText && !plane.optional);
    if requires_file_text && surviving_files.is_empty() {
        return false;
    }
    let requires_diff = canon
        .inspect
        .iter()
        .any(|plane| plane.token == InspectToken::Diff && !plane.optional);
    !requires_diff
        || surviving_files
            .iter()
            .any(|file| intake.diffs.contains_key(file.as_str()))
}

fn resolve_pending_canon(
    canon_ref: &str,
    join_items: Vec<String>,
    pending_for_canon: &BTreeMap<String, Vec<String>>,
    env: &ResolveEnv<'_>,
) -> Option<Vec<String>> {
    let empty_scores = BTreeMap::new();
    let canon = load_canon_for_ref(canon_ref, env.discovery, env.workspace);
    let compiled: Option<(
        Option<CanonScope>,
        &crate::policy::FileTypeCatalog,
        Vec<CompiledPathPolicyRule>,
    )> = canon.as_ref().map(|c| {
        let scope = c.scope.as_deref().map(|s| CanonScope(s.to_string()));
        let catalog = env.registry.catalog_for_canon(c);
        let semantic_catalog = env.semantic_registry.catalog_for_canon(c);
        let rules = c
            .trigger_policy_chain
            .iter()
            .filter_map(|entry| {
                compile_path_policy_entry_with_catalogs(entry, catalog, semantic_catalog).ok()
            })
            .collect();
        (scope, catalog, rules)
    });

    let mut surviving_files = Vec::new();
    let mut surviving_metadata = Vec::new();
    for item in join_items {
        if METADATA_PLANES.contains(&item.as_str()) {
            surviving_metadata.push(item);
            continue;
        }
        if !pending_for_canon.contains_key(&item) {
            surviving_files.push(item);
            continue;
        }
        let exhibit_scores = env.scores.get(&item).unwrap_or(&empty_scores);
        let allowed = if let Some((scope, catalog, rules)) = &compiled {
            let rel_in_scope =
                scope_relative_path(&item, scope.as_ref()).unwrap_or_else(|| item.clone());
            let mut provider = ClassifyContentProvider {
                file: &item,
                intake: env.intake,
                workspace: env.workspace,
                workspace_root: env.workspace_root,
                cached_content: None,
            };
            evaluate_trigger_policy_chain_with_semantic_scores(
                rules,
                PathPolicyTarget {
                    scope_rel_path: Path::new(&rel_in_scope),
                    workspace_rel_path: Path::new(&item),
                },
                catalog,
                &mut provider,
                exhibit_scores,
                env.threshold,
            ) == PolicyAction::Allow
        } else {
            pending_for_canon.get(&item).is_some_and(|slugs| {
                slugs
                    .iter()
                    .any(|s| exhibit_scores.get(s).copied().unwrap_or(0.0) >= env.threshold)
            })
        };
        if allowed {
            surviving_files.push(item);
        }
    }

    let file_planes_ok = match canon.as_ref() {
        Some(c) => required_file_planes_satisfied(c, &surviving_files, env.intake),
        None => !surviving_files.is_empty(),
    };
    if !file_planes_ok || (surviving_files.is_empty() && surviving_metadata.is_empty()) {
        return None;
    }

    let mut merged = surviving_files;
    merged.extend(surviving_metadata);
    Some(merged)
}

/// Folds raw per-exhibit `scores` at `threshold` against `discovery.pending_semantic_classes` to compute
/// the pruned `candidate_canons`, `active_exhibits`, and `triggers_join` for downstream stages.
pub(super) fn resolve_pipeline_projection(
    intake: &CaseloadIntake,
    discovery: &CaseloadDiscovery,
    workspace: &WorkspaceSnapshot,
    workspace_root: Option<&Path>,
    semantic_registry: &WorkspaceSemanticClassRegistry,
    scores: &BTreeMap<String, BTreeMap<String, f64>>,
    threshold: f64,
) -> ResolvedPipelineProjection {
    let registry =
        WorkspaceFileTypeRegistry::compile(&workspace.file_type_files).unwrap_or_default();
    let env = ResolveEnv {
        intake,
        discovery,
        workspace,
        workspace_root,
        registry: &registry,
        semantic_registry,
        scores,
        threshold,
    };
    let mut acc = ProjectionAccumulator::default();

    for canon_ref in &discovery.candidate_canons {
        let join_items = discovery
            .triggers_join
            .get(canon_ref)
            .cloned()
            .unwrap_or_default();
        let Some(pending_for_canon) = discovery.pending_semantic_classes.get(canon_ref) else {
            acc.retain_canon(canon_ref, join_items);
            continue;
        };
        if let Some(merged) = resolve_pending_canon(canon_ref, join_items, pending_for_canon, &env)
        {
            acc.retain_canon(canon_ref, merged);
        }
    }

    acc.finish()
}
