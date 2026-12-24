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

//! Core domain execution engine for the `discover` Caseload DAG stage (`docs/architecture/nodes/discover.md`).

mod content;
mod evaluate;
mod filter;
pub mod glob_matcher;
pub mod workspace;

pub use glob_matcher::{
    DEFAULT_CANON_GLOB, DEFAULT_IGNORES, GlobPattern, GlobSyntaxError, is_ignored_path,
    is_wildcard_pattern, normalize_workspace_path, scope_relative_path,
};
pub use workspace::{WorkspaceSnapshot, parse_canon_or_fallback};

use crate::canon::{Canon, CanonSourceKind, ParseCanonOptions};
use crate::caseload::{
    ActiveExhibits, Caseload, CaseloadDiscovery, CaseloadIntake, DiscoveryMode, FileChangeStatus,
    IntakeScope,
};
use crate::policy::{
    PolicyError, WorkspaceFileTypeRegistry, WorkspacePolicySet, WorkspaceSemanticClassRegistry,
};
pub use content::{resolve_raw_file_head, resolve_scannable_file_content};
use evaluate::{
    DiscoverEvalContext, evaluate_candidate_canon, warn_nested_workspace_configs,
    warn_unmatched_embedded_selectors,
};
use filter::{CanonFilterOptions, count_active_corpus, filter_canons};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::path::Path;

/// Domain input parameters for executing the `discover` pipeline stage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoverOptions {
    /// Whether to bypass path trigger intersection and promote all discoverable canons (`--all-canons`).
    pub all_canons: bool,

    /// Optional explicit canon file paths or glob patterns restricting candidate canons (`--canon <path|glob>`).
    pub canon_patterns: Vec<String>,

    /// Whether compile-time embedded `standard:*` canons are included during discovery (`--standard-canons` / `--no-standard-canons`; default: `true`).
    pub include_standard_canons: bool,

    /// Whether local workspace `.canons/**` canons are included during discovery (default: `true`; set to `false` when evaluating an isolated `--canon-name`).
    pub include_workspace_canons: bool,

    /// Optional ephemeral inline canons (`inline:<name>` -> raw Markdown) supplied directly via CLI/API.
    pub inline_canons: BTreeMap<String, String>,
}

impl Default for DiscoverOptions {
    fn default() -> Self {
        Self {
            all_canons: false,
            canon_patterns: Vec::new(),
            include_standard_canons: true,
            include_workspace_canons: true,
            inline_canons: BTreeMap::new(),
        }
    }
}

/// Domain errors produced during `discover` execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoverError {
    /// Invoked without `caseload.intake` and without `all_canons: true`.
    MissingInputSource,
    /// Invalid glob pattern syntax in `--canon` or target directives.
    InvalidGlob(GlobSyntaxError),
    /// Target or canon path attempts directory traversal (`..`) escaping the workspace root.
    PathEscapesWorkspace { path: String },
    /// Malformed or schema-invalid `<scope>/.canons/policy-chains.yaml` policy file (`SPEC.md` §7.2).
    InvalidPolicyFile { path: String, message: String },
    /// Workspace filesystem traversal or file read error.
    Io { path: String, message: String },
}

impl fmt::Display for DiscoverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingInputSource => write!(
                f,
                "No filing input source or `--all-canons` scope provided for `discover`.\n  \
                 Hint: Pass `--all-canons` to enumerate all repository canons, \
                 pipe a diff (`git diff origin/main | canon-clerk discover --diff -`), \
                 specify target paths (`canon-clerk discover src/lib.rs`), \
                 or pass `--caseload <PATH>`."
            ),
            Self::InvalidGlob(err) => write!(
                f,
                "{err}\n  Hint: Check for unclosed `[` brackets or `{{` braces in glob patterns."
            ),
            Self::PathEscapesWorkspace { path } => write!(
                f,
                "Path `{path}` escapes the workspace root directory.\n  \
                 Hint: All target and canon paths must reside within the repository workspace."
            ),
            Self::InvalidPolicyFile { path, message } => write!(
                f,
                "Invalid workspace policy file `{path}`: {message}\n  \
                 Hint: Define a top-level `canon-policy-chain:` list of `allow:`/`deny:` entries \
                 with optional `exhibits:` globs (e.g., `canon-policy-chain: [{{ deny: \"standard:**\", exhibits: [\"third_party/**\"] }}]`), \
                 and keep runtime provider credentials and budgets in `~/.config/canon-clerk/config.json`."
            ),
            Self::Io { path, message } => write!(f, "Failed to read `{path}`: {message}"),
        }
    }
}

impl std::error::Error for DiscoverError {}

impl From<GlobSyntaxError> for DiscoverError {
    fn from(err: GlobSyntaxError) -> Self {
        Self::InvalidGlob(err)
    }
}

impl From<PolicyError> for DiscoverError {
    fn from(err: PolicyError) -> Self {
        match err {
            PolicyError::InvalidPolicyFile { path, message } => {
                Self::InvalidPolicyFile { path, message }
            }
            PolicyError::Io { path, message } => Self::Io { path, message },
        }
    }
}

/// Executes the pure `discover` domain stage against an in-memory [`WorkspaceSnapshot`].
///
/// # Errors
///
/// Returns [`DiscoverError::MissingInputSource`] when invoked without `caseload.intake` and
/// `options.all_canons == false`, [`DiscoverError::InvalidPolicyFile`] when any discovered
/// `<scope>/.canons/policy-chains.yaml` fails schema or runtime-isolation validation,
/// [`DiscoverError::InvalidGlob`] on syntactically invalid `--canon` or target glob patterns,
/// or [`DiscoverError::PathEscapesWorkspace`] when a target or canon path escapes the workspace root.
pub fn execute_discover(
    options: &DiscoverOptions,
    caseload: Caseload,
    workspace: &WorkspaceSnapshot,
) -> Result<Caseload, DiscoverError> {
    execute_discover_with_root(options, caseload, workspace, workspace.disk_root.as_deref())
}

fn execute_discover_with_root(
    options: &DiscoverOptions,
    caseload: Caseload,
    workspace: &WorkspaceSnapshot,
    workspace_root: Option<&Path>,
) -> Result<Caseload, DiscoverError> {
    if caseload.discovery.is_some()
        && !options.all_canons
        && options.canon_patterns.is_empty()
        && options.inline_canons.is_empty()
        && options.include_standard_canons
    {
        return Ok(caseload);
    }

    if caseload.intake.is_none() && !options.all_canons {
        return Err(DiscoverError::MissingInputSource);
    }

    warn_nested_workspace_configs(&workspace.existing_files);

    let policy_set = WorkspacePolicySet::compile(&workspace.policy_files)?;
    warn_unmatched_embedded_selectors(&policy_set);
    let policy_files = policy_set.policy_files().to_vec();
    let active_policy = options.canon_patterns.is_empty().then_some(&policy_set);

    let file_type_registry = WorkspaceFileTypeRegistry::compile(&workspace.file_type_files)?;
    let semantic_class_registry =
        WorkspaceSemanticClassRegistry::compile(&workspace.semantic_class_files)?;
    let provenance = DiscoveredProvenance {
        policy_files,
        file_type_files: path_bufs_to_strings(file_type_registry.file_type_files()),
        semantic_class_files: path_bufs_to_strings(semantic_class_registry.semantic_class_files()),
    };

    let parsed_inline_canons = parse_inline_canons(&options.inline_canons);

    let filtered_canons = filter_canons(
        &workspace.canons,
        &parsed_inline_canons,
        &CanonFilterOptions {
            canon_patterns: &options.canon_patterns,
            include_standard_canons: options.include_standard_canons,
            include_workspace_canons: options.include_workspace_canons,
        },
    )?;
    let target_files = match &caseload.intake {
        Some(intake) => materialize_target_files(intake, workspace)?,
        None => Vec::new(),
    };

    if options.all_canons {
        let discovery =
            build_all_canons_discovery(&filtered_canons, active_policy, target_files, provenance);
        return Ok(caseload.with_discovery(discovery));
    }

    let intake = caseload.intake.clone().unwrap_or_default();
    let target_file_tree = build_target_file_tree(&intake, &target_files, workspace);

    let mut eval_ctx = DiscoverEvalContext {
        intake: &intake,
        target_files: &target_files,
        target_file_tree: &target_file_tree,
        policy: active_policy,
        file_type_registry: &file_type_registry,
        semantic_class_registry: &semantic_class_registry,
        workspace,
        workspace_root,
        content_cache: HashMap::new(),
        raw_head_cache: HashMap::new(),
    };

    let discovery =
        build_triggered_discovery(&filtered_canons, active_policy, &mut eval_ctx, provenance);

    Ok(caseload.with_discovery(discovery))
}

struct DiscoveredProvenance {
    policy_files: Vec<String>,
    file_type_files: Vec<String>,
    semantic_class_files: Vec<String>,
}

fn path_bufs_to_strings(paths: &[std::path::PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

fn build_triggered_discovery(
    filtered_canons: &BTreeMap<String, &Canon>,
    active_policy: Option<&WorkspacePolicySet>,
    eval_ctx: &mut DiscoverEvalContext<'_>,
    provenance: DiscoveredProvenance,
) -> CaseloadDiscovery {
    let mut candidate_canons = Vec::new();
    let mut active_files_set = BTreeSet::new();
    let mut active_pr_title = false;
    let mut active_pr_body = false;
    let mut active_commit_messages = false;
    let mut active_linked_issues = false;
    let mut triggers_join = BTreeMap::new();
    let mut pending_semantic_classes = BTreeMap::new();

    for (canon_ref, canon) in filtered_canons {
        if let Some(eval) = evaluate_candidate_canon(canon_ref, canon, eval_ctx) {
            candidate_canons.push(canon_ref.clone());
            for f in &eval.matched_files {
                active_files_set.insert(f.clone());
            }
            active_pr_title |= eval.active_pr_title;
            active_pr_body |= eval.active_pr_body;
            active_commit_messages |= eval.active_commit_messages;
            active_linked_issues |= eval.active_linked_issues;

            let mut join_items = eval.matched_files;
            join_items.extend(eval.inspected_metadata);
            triggers_join.insert(canon_ref.clone(), join_items);
            if !eval.pending_semantic_classes.is_empty() {
                pending_semantic_classes.insert(canon_ref.clone(), eval.pending_semantic_classes);
            }
        }
    }

    let inline_canons = collect_inline_canons(&candidate_canons, filtered_canons);

    let active_exhibits = ActiveExhibits {
        files: active_files_set.into_iter().collect(),
        pr_title: active_pr_title.then_some(true),
        pr_body: active_pr_body.then_some(true),
        commit_messages: active_commit_messages.then_some(true),
        linked_issues: active_linked_issues.then_some(true),
    };

    CaseloadDiscovery {
        mode: DiscoveryMode::Triggered,
        universe_count: Some(filtered_canons.len()),
        corpus_count: Some(count_active_corpus(filtered_canons, active_policy)),
        target_files: eval_ctx.target_files.to_vec(),
        policy_files: provenance.policy_files,
        file_type_files: provenance.file_type_files,
        semantic_class_files: provenance.semantic_class_files,
        candidate_canons,
        inline_canons,
        active_exhibits,
        triggers_join,
        pending_semantic_classes,
    }
}

/// Materializes a [`WorkspaceSnapshot`] from `workspace_root` on disk and executes [`execute_discover`].
///
/// # Errors
///
/// Returns [`DiscoverError::Io`] on workspace traversal or file-read failures, in addition to any
/// [`DiscoverError`] condition raised by [`execute_discover`] (`MissingInputSource`,
/// `InvalidPolicyFile`, `InvalidGlob`, or `PathEscapesWorkspace`).
pub fn execute_discover_on_disk(
    options: &DiscoverOptions,
    caseload: Caseload,
    workspace_root: &Path,
) -> Result<Caseload, DiscoverError> {
    if caseload.discovery.is_some()
        && !options.all_canons
        && options.canon_patterns.is_empty()
        && options.inline_canons.is_empty()
        && options.include_standard_canons
    {
        return Ok(caseload);
    }
    if caseload.intake.is_none() && !options.all_canons {
        return Err(DiscoverError::MissingInputSource);
    }
    let mut snapshot = WorkspaceSnapshot::from_disk_with_standard(
        workspace_root,
        &options.canon_patterns,
        options.include_standard_canons,
    )?;
    snapshot.backfill_inline_canons(&options.inline_canons);
    execute_discover_with_root(options, caseload, &snapshot, Some(workspace_root))
}

fn parse_inline_canons(raw_inline_canons: &BTreeMap<String, String>) -> BTreeMap<String, Canon> {
    raw_inline_canons
        .iter()
        .map(|(source_ref, raw_markdown)| {
            let opts = ParseCanonOptions::with_source_ref(source_ref.clone());
            (
                source_ref.clone(),
                parse_canon_or_fallback(raw_markdown, &opts),
            )
        })
        .collect()
}

fn build_all_canons_discovery(
    filtered_canons: &BTreeMap<String, &Canon>,
    active_policy: Option<&WorkspacePolicySet>,
    target_files: Vec<String>,
    provenance: DiscoveredProvenance,
) -> CaseloadDiscovery {
    let candidate_canons: Vec<String> = filtered_canons
        .iter()
        .filter(|(canon_ref, canon)| {
            active_policy.is_none_or(|p| p.allows_unconditional(canon_ref, canon))
        })
        .map(|(canon_ref, _)| canon_ref.clone())
        .collect();
    let inline_canons = collect_inline_canons(&candidate_canons, filtered_canons);
    let mut triggers_join = BTreeMap::new();
    for canon_ref in &candidate_canons {
        triggers_join.insert(canon_ref.clone(), Vec::new());
    }
    let universe_count = Some(filtered_canons.len());
    let corpus_count = Some(count_active_corpus(filtered_canons, active_policy));
    CaseloadDiscovery {
        mode: DiscoveryMode::AllCanons,
        universe_count,
        corpus_count,
        target_files: target_files.clone(),
        policy_files: provenance.policy_files,
        file_type_files: provenance.file_type_files,
        semantic_class_files: provenance.semantic_class_files,
        candidate_canons,
        inline_canons,
        active_exhibits: ActiveExhibits {
            files: target_files,
            ..ActiveExhibits::default()
        },
        triggers_join,
        pending_semantic_classes: BTreeMap::new(),
    }
}

fn collect_inline_canons(
    candidate_canons: &[String],
    filtered_canons: &BTreeMap<String, &Canon>,
) -> BTreeMap<String, String> {
    candidate_canons
        .iter()
        .filter_map(|canon_ref| {
            let canon = filtered_canons.get(canon_ref)?;
            (canon.source_kind == Some(CanonSourceKind::Inline) || canon_ref.starts_with("inline:"))
                .then(|| (canon_ref.clone(), canon.raw_content.clone()))
        })
        .collect()
}

/// Materializes effective normalized POSIX target paths in deterministic lexicographical order (deduplicated).
///
/// Errors with [`DiscoverError::PathEscapesWorkspace`] on traversal escapes or [`DiscoverError::InvalidGlob`] on invalid globs.
pub fn materialize_target_files(
    intake: &CaseloadIntake,
    workspace: &WorkspaceSnapshot,
) -> Result<Vec<String>, DiscoverError> {
    let mut resolved = BTreeSet::new();

    for path in intake.diffs.keys() {
        let normalized = normalize_workspace_path(path)
            .map_err(|_| DiscoverError::PathEscapesWorkspace { path: path.clone() })?;
        if normalized != "." {
            resolved.insert(normalized);
        }
    }

    if intake.scope == IntakeScope::AllTargets {
        for file in &workspace.existing_files {
            resolved.insert(file.clone());
        }
    }

    for directive in &intake.target_paths {
        if is_wildcard_pattern(directive) {
            if directive.replace('\\', "/").split('/').any(|s| s == "..") {
                return Err(DiscoverError::PathEscapesWorkspace {
                    path: directive.clone(),
                });
            }
            let glob = GlobPattern::parse(directive)?;
            for file in &workspace.existing_files {
                if glob.is_match(file) {
                    resolved.insert(file.clone());
                }
            }
        } else {
            let normalized = normalize_workspace_path(directive).map_err(|_| {
                DiscoverError::PathEscapesWorkspace {
                    path: directive.clone(),
                }
            })?;
            if normalized == "." {
                for file in &workspace.existing_files {
                    resolved.insert(file.clone());
                }
            } else {
                let dir_prefix = format!("{normalized}/");
                let dir_matches: Vec<&String> = workspace
                    .existing_files
                    .iter()
                    .filter(|f| f.starts_with(&dir_prefix))
                    .collect();
                if !dir_matches.is_empty() {
                    for f in dir_matches {
                        resolved.insert(f.clone());
                    }
                } else {
                    resolved.insert(normalized);
                }
            }
        }
    }

    Ok(resolved.into_iter().collect())
}

fn build_target_file_tree(
    intake: &CaseloadIntake,
    target_files: &[String],
    workspace: &WorkspaceSnapshot,
) -> BTreeSet<String> {
    let mut tree = workspace.existing_files.clone();
    for f in target_files {
        tree.insert(f.clone());
    }
    for (path, artifact) in &intake.diffs {
        if artifact.status == FileChangeStatus::Deleted {
            tree.remove(path);
        } else {
            tree.insert(path.clone());
        }
    }
    tree
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canon::ParseCanonOptions;
    use crate::caseload::{FileArtifact, LinkedIssueContext};

    fn sample_workspace() -> WorkspaceSnapshot {
        WorkspaceSnapshot::new()
            .with_file("src/lib.rs")
            .with_file("src/cli/mod.rs")
            .with_file("packages/ui/package.json")
            .with_file("packages/ui/src/button.tsx")
            .with_file("docs/README.md")
            .with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - allow: \"src/**/*.rs\"\n---\n# Rust Code Rule\n\nRust code MUST obey invariants.",
                &ParseCanonOptions::with_source_ref(".canons/rust/rust-code-rule.md"),
            )
            .with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - allow: \"src/**/*.tsx\"\nexists:\n  - \"package.json\"\n---\n# UI Button Rule\n\nUI components MUST use tokens.",
                &ParseCanonOptions::with_source_ref("packages/ui/.canons/ui-button-rule.md"),
            )
            .with_canon_markdown(
                "---\ninspect:\n  - pr_title\n---\n# PR Title Rule\n\nPR titles MUST use Conventional Commits.",
                &ParseCanonOptions::with_source_ref(".canons/git/pr-title-rule.md"),
            )
    }

    mod source_and_fast_forward {
        use super::*;

        #[test]
        fn test_missing_intake_without_all_canons_fails() {
            let ws = sample_workspace();
            let err = execute_discover(&DiscoverOptions::default(), Caseload::new(), &ws)
                .expect_err("naked discover must fail");
            assert_eq!(err, DiscoverError::MissingInputSource);
            assert!(err.to_string().contains("Hint:"));
        }

        #[test]
        fn test_fast_forwards_when_discovery_already_present() {
            let ws = sample_workspace();
            let existing = Caseload::new().with_discovery(CaseloadDiscovery {
                mode: DiscoveryMode::Triggered,
                target_files: vec!["src/lib.rs".to_string()],
                policy_files: Vec::new(),
                candidate_canons: vec![".canons/rust/rust-code-rule.md".to_string()],
                active_exhibits: ActiveExhibits::default(),
                triggers_join: BTreeMap::new(),
                ..CaseloadDiscovery::default()
            });

            let result = execute_discover(&DiscoverOptions::default(), existing.clone(), &ws)
                .expect("fast-forward must succeed");
            assert_eq!(result, existing);
        }
    }

    mod exhibit_materialization {
        use super::*;

        #[test]
        fn test_materializes_directory_and_glob_target_directives() {
            let ws = sample_workspace();
            let intake = CaseloadIntake {
                target_paths: vec!["src".to_string(), "packages/ui/**/*.tsx".to_string()],
                ..CaseloadIntake::default()
            };
            let caseload = Caseload::new().with_intake(intake);
            let enriched =
                execute_discover(&DiscoverOptions::default(), caseload, &ws).expect("discover");
            let disc = enriched.discovery.expect("discovery populated");

            assert_eq!(
                disc.target_files,
                vec![
                    "packages/ui/src/button.tsx".to_string(),
                    "src/cli/mod.rs".to_string(),
                    "src/lib.rs".to_string(),
                ]
            );
        }

        #[test]
        fn test_rejects_target_path_escaping_workspace() {
            let ws = sample_workspace();
            let intake = CaseloadIntake {
                target_paths: vec!["../outside.rs".to_string()],
                ..CaseloadIntake::default()
            };
            let caseload = Caseload::new().with_intake(intake);
            let err = execute_discover(&DiscoverOptions::default(), caseload, &ws)
                .expect_err("traversal must fail");
            assert!(matches!(err, DiscoverError::PathEscapesWorkspace { .. }));
        }
    }

    mod plenary_all_canons {
        use super::*;

        #[test]
        fn test_all_canons_promotes_entire_corpus_without_intake() {
            let ws = sample_workspace();
            let opts = DiscoverOptions {
                all_canons: true,
                ..DiscoverOptions::default()
            };
            let enriched = execute_discover(&opts, Caseload::new(), &ws).expect("all-canons");
            let disc = enriched.discovery.expect("discovery populated");

            assert_eq!(disc.mode, DiscoveryMode::AllCanons);
            assert_eq!(
                disc.candidate_canons,
                vec![
                    ".canons/git/pr-title-rule.md".to_string(),
                    ".canons/rust/rust-code-rule.md".to_string(),
                    "packages/ui/.canons/ui-button-rule.md".to_string(),
                ]
            );
        }
    }

    mod scope_and_exists_preconditions {
        use super::*;

        #[test]
        fn test_scoped_canon_only_activates_on_files_inside_scope_with_met_exists() {
            let ws = sample_workspace();
            let intake = CaseloadIntake {
                target_paths: vec!["src/lib.rs".to_string()],
                ..CaseloadIntake::default()
            };
            let enriched = execute_discover(
                &DiscoverOptions::default(),
                Caseload::new().with_intake(intake),
                &ws,
            )
            .expect("discover");
            let disc = enriched.discovery.expect("discovery");

            assert_eq!(
                disc.candidate_canons,
                vec![".canons/rust/rust-code-rule.md".to_string()]
            );

            let ui_intake = CaseloadIntake {
                target_paths: vec!["packages/ui/src/button.tsx".to_string()],
                ..CaseloadIntake::default()
            };
            let ui_enriched = execute_discover(
                &DiscoverOptions::default(),
                Caseload::new().with_intake(ui_intake),
                &ws,
            )
            .expect("discover ui");
            let ui_disc = ui_enriched.discovery.expect("ui discovery");
            assert_eq!(
                ui_disc.candidate_canons,
                vec!["packages/ui/.canons/ui-button-rule.md".to_string()]
            );
        }

        #[test]
        fn test_prunes_canon_when_exists_precondition_deleted_in_diff() {
            let ws = sample_workspace();
            let mut diffs = BTreeMap::new();
            diffs.insert(
                "packages/ui/package.json".to_string(),
                FileArtifact {
                    path: "packages/ui/package.json".to_string(),
                    status: FileChangeStatus::Deleted,
                    previous_path: None,
                    lines_added: 0,
                    lines_deleted: 10,
                    patch: None,
                    patch_omission_reason: None,
                    content: None,
                    content_omission_reason: None,
                },
            );
            let intake = CaseloadIntake {
                target_paths: vec!["packages/ui/src/button.tsx".to_string()],
                diffs,
                ..CaseloadIntake::default()
            };
            let enriched = execute_discover(
                &DiscoverOptions::default(),
                Caseload::new().with_intake(intake),
                &ws,
            )
            .expect("discover with deleted exists file");
            let disc = enriched.discovery.expect("discovery");

            assert!(disc.candidate_canons.is_empty());
        }
    }

    mod bipartite_inspect_and_mutual_pruning {
        use super::*;

        #[test]
        fn test_mutual_pruning_drops_uninspected_files_and_metadata() {
            let ws = sample_workspace();
            let intake = CaseloadIntake {
                pr_title: Some("feat: update rust and docs".to_string()),
                linked_issues: Some(vec![LinkedIssueContext {
                    number: 1,
                    title: None,
                    author: None,
                    labels: Vec::new(),
                    body: None,
                    url: None,
                }]),
                target_paths: vec!["src/lib.rs".to_string(), "docs/README.md".to_string()],
                ..CaseloadIntake::default()
            };
            let enriched = execute_discover(
                &DiscoverOptions::default(),
                Caseload::new().with_intake(intake),
                &ws,
            )
            .expect("discover");
            let disc = enriched.discovery.expect("discovery");

            // docs/README.md is not matched by any canon, so it is pruned from active_exhibits.files
            assert_eq!(disc.active_exhibits.files, vec!["src/lib.rs".to_string()]);
            assert_eq!(disc.active_exhibits.pr_title, Some(true));
            // linked_issues is not inspected by any surviving canon, so it is pruned (None)
            assert_eq!(disc.active_exhibits.linked_issues, None);
        }
    }

    mod standard_sourcing_and_isolation {
        use super::*;

        #[test]
        fn test_standard_canons_do_not_pollute_existing_files_or_all_targets() {
            let ws = WorkspaceSnapshot::new()
                .with_file("src/lib.rs")
                .with_standard();
            assert_eq!(
                ws.existing_files,
                BTreeSet::from(["src/lib.rs".to_string()])
            );
            assert!(
                ws.canons.keys().any(|k| k.starts_with("standard:cli/")),
                "expected embedded standard:cli/* canons to be loaded"
            );

            let intake = CaseloadIntake {
                scope: IntakeScope::AllTargets,
                ..CaseloadIntake::default()
            };
            let enriched = execute_discover(
                &DiscoverOptions::default(),
                Caseload::new().with_intake(intake),
                &ws,
            )
            .expect("discover --all-targets with standard canons");
            let disc = enriched.discovery.expect("discovery");
            assert_eq!(disc.target_files, vec!["src/lib.rs".to_string()]);
            assert!(
                disc.target_files
                    .iter()
                    .all(|path| !path.starts_with("standard:"))
            );
        }

        #[test]
        fn test_include_standard_canons_false_excludes_embedded_canons_while_keeping_local() {
            let ws = WorkspaceSnapshot::new()
                .with_file("src/lib.rs")
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: \"src/**/*.rs\"\n---\nLocal rule MUST hold.\n",
                    &ParseCanonOptions::with_source_ref(".canons/local-rule.md"),
                )
                .with_standard();

            let opts = DiscoverOptions {
                all_canons: true,
                include_standard_canons: false,
                ..DiscoverOptions::default()
            };
            let enriched = execute_discover(&opts, Caseload::new(), &ws).expect("no-standard");
            let disc = enriched.discovery.expect("discovery");
            assert_eq!(
                disc.candidate_canons,
                vec![".canons/local-rule.md".to_string()]
            );
        }

        #[test]
        fn test_standard_canon_filter_globs_support_exact_prefix_and_wildcard_selectors() {
            let ws = WorkspaceSnapshot::new().with_standard();
            let sample_ref = ws
                .canons
                .keys()
                .find(|k| k.starts_with("standard:cli/"))
                .expect("at least one embedded standard:cli/* canon")
                .clone();

            // 1. Exact ref (without .md)
            let exact = execute_discover(
                &DiscoverOptions {
                    all_canons: true,
                    canon_patterns: vec![sample_ref.clone()],
                    include_standard_canons: true,
                    ..DiscoverOptions::default()
                },
                Caseload::new(),
                &ws,
            )
            .expect("exact standard ref");
            assert_eq!(
                exact.discovery.expect("disc").candidate_canons,
                vec![sample_ref.clone()]
            );

            // 2. Exact ref with optional .canon.md suffix
            let exact_canon_md = execute_discover(
                &DiscoverOptions {
                    all_canons: true,
                    canon_patterns: vec![format!("{sample_ref}.canon.md")],
                    include_standard_canons: true,
                    ..DiscoverOptions::default()
                },
                Caseload::new(),
                &ws,
            )
            .expect("exact standard ref with .canon.md");
            assert_eq!(
                exact_canon_md.discovery.expect("disc").candidate_canons,
                vec![sample_ref.clone()]
            );

            // 2b. Plain .md suffix is strictly NOT stripped for standard refs
            let plain_md = execute_discover(
                &DiscoverOptions {
                    all_canons: true,
                    canon_patterns: vec![format!("{sample_ref}.md")],
                    include_standard_canons: true,
                    ..DiscoverOptions::default()
                },
                Caseload::new(),
                &ws,
            )
            .expect("plain .md standard ref");
            assert!(
                plain_md
                    .discovery
                    .expect("disc")
                    .candidate_canons
                    .is_empty()
            );

            // 3. Domain prefix (`standard:cli`)
            let domain = execute_discover(
                &DiscoverOptions {
                    all_canons: true,
                    canon_patterns: vec!["standard:cli".to_string()],
                    include_standard_canons: true,
                    ..DiscoverOptions::default()
                },
                Caseload::new(),
                &ws,
            )
            .expect("domain prefix");
            let domain_canons = domain.discovery.expect("disc").candidate_canons;
            assert!(!domain_canons.is_empty());
            assert!(domain_canons.iter().all(|c| c.starts_with("standard:cli/")));

            // 4. Glob (`standard:security/**`)
            let security = execute_discover(
                &DiscoverOptions {
                    all_canons: true,
                    canon_patterns: vec!["standard:security/**".to_string()],
                    include_standard_canons: true,
                    ..DiscoverOptions::default()
                },
                Caseload::new(),
                &ws,
            )
            .expect("security glob");
            let sec_canons = security.discovery.expect("disc").candidate_canons;
            assert!(!sec_canons.is_empty());
            assert!(
                sec_canons
                    .iter()
                    .all(|c| c.starts_with("standard:security/"))
            );

            // 5. Wildcard (`standard:**`)
            let all_s = execute_discover(
                &DiscoverOptions {
                    all_canons: true,
                    canon_patterns: vec!["standard:**".to_string()],
                    include_standard_canons: true,
                    ..DiscoverOptions::default()
                },
                Caseload::new(),
                &ws,
            )
            .expect("standard wildcard");
            assert_eq!(
                all_s.discovery.expect("disc").candidate_canons.len(),
                crate::embedded::standard_canons().len()
            );
        }

        #[test]
        fn test_canon_authoring_triggers_match_standard_and_local_canons_but_not_readme() {
            let ws = WorkspaceSnapshot::new()
                .with_file(".canons/README.md")
                .with_file(".canons/local-rule.canon.md")
                .with_file("canons/standard/cli/example-rule.canon.md")
                .with_standard();

            // 1. Modifying canons/standard/**/*.canon.md triggers standard:canon-authoring/*
            let standard_edit = Caseload::new().with_intake(CaseloadIntake {
                target_paths: vec!["canons/standard/cli/example-rule.canon.md".to_string()],
                ..CaseloadIntake::default()
            });
            let disc_standard = execute_discover(
                &DiscoverOptions {
                    canon_patterns: vec!["standard:canon-authoring".to_string()],
                    include_standard_canons: true,
                    ..DiscoverOptions::default()
                },
                standard_edit,
                &ws,
            )
            .expect("discover standard canon edit")
            .discovery
            .expect("discovery");
            assert!(
                disc_standard.candidate_canons.contains(
                    &"standard:canon-authoring/multi-obligation-canon-invariants-are-forbidden"
                        .to_string()
                )
            );

            // 2. Modifying .canons/*.canon.md triggers standard:canon-authoring/*
            let local_edit = Caseload::new().with_intake(CaseloadIntake {
                target_paths: vec![".canons/local-rule.canon.md".to_string()],
                ..CaseloadIntake::default()
            });
            let disc_local = execute_discover(
                &DiscoverOptions {
                    canon_patterns: vec!["standard:canon-authoring".to_string()],
                    include_standard_canons: true,
                    ..DiscoverOptions::default()
                },
                local_edit,
                &ws,
            )
            .expect("discover local canon edit")
            .discovery
            .expect("discovery");
            assert!(
                disc_local.candidate_canons.contains(
                    &"standard:canon-authoring/multi-obligation-canon-invariants-are-forbidden"
                        .to_string()
                )
            );

            // 3. Modifying non-canon .canons/README.md does NOT trigger standard:canon-authoring/*
            let readme_edit = Caseload::new().with_intake(CaseloadIntake {
                target_paths: vec![".canons/README.md".to_string()],
                ..CaseloadIntake::default()
            });
            let disc_readme = execute_discover(
                &DiscoverOptions {
                    canon_patterns: vec!["standard:canon-authoring".to_string()],
                    include_standard_canons: true,
                    ..DiscoverOptions::default()
                },
                readme_edit,
                &ws,
            )
            .expect("discover .canons/README.md edit")
            .discovery
            .expect("discovery");
            assert!(disc_readme.candidate_canons.is_empty());
        }
    }

    mod workspace_policy_config {
        use super::*;
        use crate::caseload::WorkspaceState;

        fn monorepo_workspace() -> WorkspaceSnapshot {
            WorkspaceSnapshot::new()
                .with_file("src/lib.rs")
                .with_file("src/legacy/old.rs")
                .with_file("packages/ui/src/button.tsx")
                .with_file("packages/ui/src/generated.tsx")
                .with_file("packages/ui/vendor/lib.tsx")
                .with_file("packages/ui/nested/deep.tsx")
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: \"**/*.{rs,tsx}\"\n---\n# Root Arch Rule\n\nRoot arch rule MUST hold.",
                    &ParseCanonOptions::with_source_ref(".canons/architecture/foo.canon.md"),
                )
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: \"**/*.{rs,tsx}\"\n---\n# Root Style Rule\n\nRoot style rule MUST hold.",
                    &ParseCanonOptions::with_source_ref(".canons/style/bar.canon.md"),
                )
                .with_canon_markdown(
                    "---\ninspect:\n  - pr_title\n---\n# PR Title Policy Rule\n\nPR titles MUST be concise.",
                    &ParseCanonOptions::with_source_ref(".canons/git/pr-title.canon.md"),
                )
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: \"**/*.tsx\"\n---\n# UI Local Rule\n\nUI components MUST use tokens.",
                    &ParseCanonOptions::with_source_ref("packages/ui/.canons/ui/tokens.canon.md"),
                )
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: \"**/*.tsx\"\n---\n# Nested Local Rule\n\nNested code MUST be pure.",
                    &ParseCanonOptions::with_source_ref(
                        "packages/ui/nested/.canons/pure.canon.md",
                    ),
                )
        }

        #[test]
        fn test_ordered_first_match_wins_and_default_allow() {
            let ws = monorepo_workspace().with_policy_file(
                ".canons/policy-chains.yaml",
                "canon-policy-chain:\n  - allow: \"architecture/foo\"\n  - deny: \"architecture/**\"\n",
            );
            let intake = CaseloadIntake {
                target_paths: vec!["src/lib.rs".to_string()],
                ..CaseloadIntake::default()
            };
            let disc = execute_discover(
                &DiscoverOptions {
                    include_standard_canons: false,
                    ..DiscoverOptions::default()
                },
                Caseload::new().with_intake(intake),
                &ws,
            )
            .expect("discover")
            .discovery
            .expect("discovery");

            assert_eq!(
                disc.policy_files,
                vec![".canons/policy-chains.yaml".to_string()]
            );
            assert_eq!(
                disc.candidate_canons,
                vec![
                    ".canons/architecture/foo.canon.md".to_string(),
                    ".canons/style/bar.canon.md".to_string(),
                ]
            );
        }

        #[test]
        fn test_nearest_scope_cascade_fallthrough_and_subtree_isolation() {
            let ws = monorepo_workspace()
                .with_policy_file(
                    ".canons/policy-chains.yaml",
                    "canon-policy-chain:\n  - deny: \"style/bar\"\n",
                )
                .with_policy_file(
                    "packages/ui/.canons/policy-chains.yaml",
                    "canon-policy-chain:\n  - allow: \"parents:style/bar\"\n  - deny: \"parents:architecture/foo\"\n",
                )
                .with_policy_file(
                    "packages/ui/vendor/.canons/policy-chains.yaml",
                    "canon-policy-chain:\n  - deny: all\n",
                );

            // 1. In packages/ui/src/button.tsx: child re-allows parents:style/bar, denies parents:architecture/foo,
            //    and allows its own ui/tokens by default.
            let ui_disc = execute_discover(
                &DiscoverOptions {
                    include_standard_canons: false,
                    ..DiscoverOptions::default()
                },
                Caseload::new().with_intake(CaseloadIntake {
                    target_paths: vec!["packages/ui/src/button.tsx".to_string()],
                    ..CaseloadIntake::default()
                }),
                &ws,
            )
            .expect("ui discover")
            .discovery
            .expect("discovery");
            assert_eq!(
                ui_disc.policy_files,
                vec![
                    ".canons/policy-chains.yaml".to_string(),
                    "packages/ui/.canons/policy-chains.yaml".to_string(),
                    "packages/ui/vendor/.canons/policy-chains.yaml".to_string(),
                ]
            );
            assert_eq!(
                ui_disc.candidate_canons,
                vec![
                    ".canons/style/bar.canon.md".to_string(),
                    "packages/ui/.canons/ui/tokens.canon.md".to_string(),
                ]
            );

            // 2. In packages/ui/vendor/lib.tsx: `- deny: all` isolates the subtree completely.
            let vendor_disc = execute_discover(
                &DiscoverOptions {
                    include_standard_canons: false,
                    ..DiscoverOptions::default()
                },
                Caseload::new().with_intake(CaseloadIntake {
                    target_paths: vec!["packages/ui/vendor/lib.tsx".to_string()],
                    ..CaseloadIntake::default()
                }),
                &ws,
            )
            .expect("vendor discover")
            .discovery
            .expect("discovery");
            assert!(vendor_disc.candidate_canons.is_empty());
        }

        #[test]
        fn test_parents_selector_multilevel_and_root_noop() {
            let ws = monorepo_workspace()
                .with_policy_file(
                    ".canons/policy-chains.yaml",
                    // `parents:` in root policy matches zero canons
                    "canon-policy-chain:\n  - deny: \"parents:**\"\n",
                )
                .with_policy_file(
                    "packages/ui/nested/.canons/policy-chains.yaml",
                    // Disables both root `architecture/foo` and intermediate `ui/tokens`
                    "canon-policy-chain:\n  - deny: \"parents:architecture/foo\"\n  - deny: \"parents:ui/*\"\n",
                );

            let nested_disc = execute_discover(
                &DiscoverOptions {
                    include_standard_canons: false,
                    ..DiscoverOptions::default()
                },
                Caseload::new().with_intake(CaseloadIntake {
                    target_paths: vec!["packages/ui/nested/deep.tsx".to_string()],
                    ..CaseloadIntake::default()
                }),
                &ws,
            )
            .expect("nested discover")
            .discovery
            .expect("discovery");
            assert_eq!(
                nested_disc.candidate_canons,
                vec![
                    ".canons/style/bar.canon.md".to_string(),
                    "packages/ui/nested/.canons/pure.canon.md".to_string(),
                ]
            );

            // Root `parents:**` did not deny root canons on `src/lib.rs`
            let root_disc = execute_discover(
                &DiscoverOptions {
                    include_standard_canons: false,
                    ..DiscoverOptions::default()
                },
                Caseload::new().with_intake(CaseloadIntake {
                    target_paths: vec!["src/lib.rs".to_string()],
                    ..CaseloadIntake::default()
                }),
                &ws,
            )
            .expect("root discover")
            .discovery
            .expect("discovery");
            assert_eq!(
                root_disc.candidate_canons,
                vec![
                    ".canons/architecture/foo.canon.md".to_string(),
                    ".canons/style/bar.canon.md".to_string(),
                ]
            );
        }

        #[test]
        fn test_canon_md_extension_normalization_and_exhibits_filtering() {
            let ws = monorepo_workspace().with_policy_file(
                ".canons/policy-chains.yaml",
                "canon-policy-chain:\n  - deny: \"architecture/foo.canon.md\"\n    exhibits: \"src/legacy/**\"\n  - deny: \"style/*.canon.md\"\n    exhibits: [\"src/legacy/**\", \"src/lib.rs\"]\n",
            );

            let disc = execute_discover(
                &DiscoverOptions {
                    include_standard_canons: false,
                    ..DiscoverOptions::default()
                },
                Caseload::new().with_intake(CaseloadIntake {
                    target_paths: vec!["src/lib.rs".to_string(), "src/legacy/old.rs".to_string()],
                    ..CaseloadIntake::default()
                }),
                &ws,
            )
            .expect("discover")
            .discovery
            .expect("discovery");

            // architecture/foo survives on src/lib.rs (only src/legacy/old.rs was filtered out)
            // style/bar has zero surviving exhibits and is dropped
            assert_eq!(
                disc.candidate_canons,
                vec![".canons/architecture/foo.canon.md".to_string()]
            );
            assert_eq!(
                disc.triggers_join.get(".canons/architecture/foo.canon.md"),
                Some(&vec!["src/lib.rs".to_string()])
            );
            assert_eq!(disc.active_exhibits.files, vec!["src/lib.rs".to_string()]);
        }

        #[test]
        fn test_all_canons_and_metadata_only_respect_unconditional_rules_only() {
            let ws = monorepo_workspace()
                .with_policy_file(
                    ".canons/policy-chains.yaml",
                    "canon-policy-chain:\n  - deny: \"architecture/foo\"\n    exhibits: \"src/**\"\n  - deny: \"style/bar\"\n  - deny: \"git/pr-title\"\n    exhibits: \"src/**\"\n",
                )
                .with_policy_file(
                    "packages/ui/.canons/policy-chains.yaml",
                    "canon-policy-chain:\n  - deny: \"ui/tokens\"\n",
                );

            // --all-canons drops unconditional denies (`style/bar`, `ui/tokens`) but keeps rules with `exhibits:`
            let all_disc = execute_discover(
                &DiscoverOptions {
                    all_canons: true,
                    include_standard_canons: false,
                    ..DiscoverOptions::default()
                },
                Caseload::new(),
                &ws,
            )
            .expect("all-canons")
            .discovery
            .expect("discovery");
            assert_eq!(
                all_disc.candidate_canons,
                vec![
                    ".canons/architecture/foo.canon.md".to_string(),
                    ".canons/git/pr-title.canon.md".to_string(),
                    "packages/ui/nested/.canons/pure.canon.md".to_string(),
                ]
            );

            // Metadata-only filing is unaffected by `deny: git/pr-title` with `exhibits: src/**`
            let meta_disc = execute_discover(
                &DiscoverOptions {
                    include_standard_canons: false,
                    ..DiscoverOptions::default()
                },
                Caseload::new().with_intake(CaseloadIntake {
                    pr_title: Some("feat: add policy".to_string()),
                    ..CaseloadIntake::default()
                }),
                &ws,
            )
            .expect("meta discover")
            .discovery
            .expect("discovery");
            assert_eq!(
                meta_disc.candidate_canons,
                vec![".canons/git/pr-title.canon.md".to_string()]
            );

            // Unconditional deny drops metadata-only canon
            let ws_denied_meta = monorepo_workspace().with_policy_file(
                ".canons/policy-chains.yaml",
                "canon-policy-chain:\n  - deny: \"git/pr-title\"\n",
            );
            let denied_meta_disc = execute_discover(
                &DiscoverOptions {
                    include_standard_canons: false,
                    ..DiscoverOptions::default()
                },
                Caseload::new().with_intake(CaseloadIntake {
                    pr_title: Some("feat: add policy".to_string()),
                    ..CaseloadIntake::default()
                }),
                &ws_denied_meta,
            )
            .expect("denied meta discover")
            .discovery
            .expect("discovery");
            assert!(denied_meta_disc.candidate_canons.is_empty());
        }

        #[test]
        fn test_cli_precedence_canon_no_standard_and_standard() {
            let ws = monorepo_workspace().with_standard().with_policy_file(
                ".canons/policy-chains.yaml",
                "canon-policy-chain:\n  - allow: \"standard:cli/**\"\n  - deny: \"standard:**\"\n  - deny: \"architecture/foo\"\n",
            );

            // 1. --standard-canons (include_standard_canons: true) respects policy-chains.yaml deny for non-cli standard canons
            let default_disc = execute_discover(
                &DiscoverOptions {
                    all_canons: true,
                    include_standard_canons: true,
                    ..DiscoverOptions::default()
                },
                Caseload::new(),
                &ws,
            )
            .expect("default standard")
            .discovery
            .expect("discovery");
            assert!(
                default_disc
                    .candidate_canons
                    .iter()
                    .any(|c| c.starts_with("standard:cli/"))
            );
            assert!(
                !default_disc
                    .candidate_canons
                    .iter()
                    .any(|c| c.starts_with("standard:canon-authoring/"))
            );
            assert!(
                !default_disc
                    .candidate_canons
                    .contains(&".canons/architecture/foo.canon.md".to_string())
            );

            // 2. --no-standard-canons excludes all standard canons despite `allow: standard:cli/**`
            let no_standard_disc = execute_discover(
                &DiscoverOptions {
                    all_canons: true,
                    include_standard_canons: false,
                    ..DiscoverOptions::default()
                },
                Caseload::new(),
                &ws,
            )
            .expect("no-standard")
            .discovery
            .expect("discovery");
            assert!(
                !no_standard_disc
                    .candidate_canons
                    .iter()
                    .any(|c| c.starts_with("standard:"))
            );

            // 3. Explicit --canon overrides policy-chains.yaml deny rules
            let explicit_disc = execute_discover(
                &DiscoverOptions {
                    all_canons: true,
                    canon_patterns: vec![
                        ".canons/architecture/foo.canon.md".to_string(),
                        "standard:canon-authoring/multi-obligation-canon-invariants-are-forbidden"
                            .to_string(),
                    ],
                    include_standard_canons: true,
                    ..DiscoverOptions::default()
                },
                Caseload::new(),
                &ws,
            )
            .expect("explicit --canon")
            .discovery
            .expect("discovery");
            assert_eq!(
                explicit_disc.candidate_canons,
                vec![
                    ".canons/architecture/foo.canon.md".to_string(),
                    "standard:canon-authoring/multi-obligation-canon-invariants-are-forbidden"
                        .to_string(),
                ]
            );
        }

        #[test]
        fn test_nested_policy_ignored_and_workspace_state_base_ignores_diff_policy_injection() {
            let ws = monorepo_workspace()
                .with_file(".canons/security/policy-chains.yaml")
                .with_policy_file(".canons/policy-chains.yaml", "canon-policy-chain: []\n");

            // Untrusted PR diff attempts to inject `- deny: all` into `.canons/policy-chains.yaml` under `--workspace-state base`
            let mut diffs = BTreeMap::new();
            diffs.insert(
                ".canons/policy-chains.yaml".to_string(),
                FileArtifact {
                    path: ".canons/policy-chains.yaml".to_string(),
                    status: FileChangeStatus::Modified,
                    previous_path: None,
                    lines_added: 2,
                    lines_deleted: 1,
                    patch: Some(
                        "@@ -1 +1,2 @@\n-canon-policy-chain: []\n+canon-policy-chain:\n+  - deny: all\n"
                            .to_string(),
                    ),
                    patch_omission_reason: None,
                    content: Some("canon-policy-chain:\n  - deny: all\n".to_string()),
                    content_omission_reason: None,
                },
            );
            let intake = CaseloadIntake {
                workspace_state: WorkspaceState::Base,
                target_paths: vec!["src/lib.rs".to_string()],
                diffs,
                ..CaseloadIntake::default()
            };

            let disc = execute_discover(
                &DiscoverOptions {
                    include_standard_canons: false,
                    ..DiscoverOptions::default()
                },
                Caseload::new().with_intake(intake),
                &ws,
            )
            .expect("discover base state")
            .discovery
            .expect("discovery");

            // Nested policy file is NOT in policy_files; untrusted diff injection did NOT deny root canons
            assert_eq!(
                disc.policy_files,
                vec![".canons/policy-chains.yaml".to_string()]
            );
            assert_eq!(
                disc.candidate_canons,
                vec![
                    ".canons/architecture/foo.canon.md".to_string(),
                    ".canons/style/bar.canon.md".to_string(),
                ]
            );
        }

        #[test]
        fn test_commit_messages_required_plane_prunes_when_absent_and_survives_when_present() {
            let mut ws = WorkspaceSnapshot::default();
            ws.existing_files.insert("src/lib.rs".to_string());
            ws.canons.insert(
                ".canons/commits.canon.md".to_string(),
                crate::canon::parse_canon(
                    "---\ntrigger-policy-chain:\n  - allow: \"**/*\"\ninspect:\n  - diff\n  - commit_messages\n---\nCommits must follow convention.\n",
                    &crate::canon::ParseCanonOptions {
                        source_ref: Some(".canons/commits.canon.md".to_string()),
                        ..Default::default()
                    },
                )
                .unwrap(),
            );

            let mut diffs = BTreeMap::new();
            diffs.insert(
                "src/lib.rs".to_string(),
                FileArtifact {
                    path: "src/lib.rs".to_string(),
                    status: FileChangeStatus::Modified,
                    previous_path: None,
                    lines_added: 1,
                    lines_deleted: 0,
                    patch: Some("@@ -1,1 +1,2 @@\n fn a() {}\n+fn b() {}".to_string()),
                    patch_omission_reason: None,
                    content: None,
                    content_omission_reason: None,
                },
            );
            let base_intake = CaseloadIntake {
                diffs,
                ..CaseloadIntake::default()
            };

            let pruned = execute_discover(
                &DiscoverOptions {
                    include_standard_canons: false,
                    ..DiscoverOptions::default()
                },
                Caseload::new().with_intake(base_intake.clone()),
                &ws,
            )
            .expect("discover without commits")
            .discovery
            .expect("discovery");
            assert!(pruned.candidate_canons.is_empty());
            assert_eq!(pruned.active_exhibits.commit_messages, None);

            let with_commits = CaseloadIntake {
                commit_messages: Some(vec![crate::caseload::CommitMessageContext {
                    sha: Some("abc1234".to_string()),
                    message: "feat(cli): add commit messages".to_string(),
                }]),
                ..base_intake
            };
            let matched = execute_discover(
                &DiscoverOptions {
                    include_standard_canons: false,
                    ..DiscoverOptions::default()
                },
                Caseload::new().with_intake(with_commits),
                &ws,
            )
            .expect("discover with commits")
            .discovery
            .expect("discovery");
            assert_eq!(
                matched.candidate_canons,
                vec![".canons/commits.canon.md".to_string()]
            );
            assert_eq!(matched.active_exhibits.commit_messages, Some(true));
            assert!(
                matched
                    .triggers_join
                    .get(".canons/commits.canon.md")
                    .unwrap()
                    .contains(&"commit_messages".to_string())
            );
        }

        fn file_text_vs_diff_test_workspace() -> WorkspaceSnapshot {
            let mut ws = WorkspaceSnapshot::default();
            ws.existing_files.insert("src/diff_file.rs".to_string());
            ws.existing_files.insert("src/snapshot_file.rs".to_string());
            ws.file_contents.insert(
                "src/diff_file.rs".to_string(),
                "pub fn changed() {}\n".to_string(),
            );
            ws.file_contents.insert(
                "src/snapshot_file.rs".to_string(),
                "pub fn static_only() {}\n".to_string(),
            );

            for (path, raw) in [
                (
                    ".canons/default-plane.canon.md",
                    "Default canons MUST inspect file_text.\n",
                ),
                (
                    ".canons/file-text-only.canon.md",
                    "---\ninspect:\n  - file_text\n---\nStatic canons MUST inspect file_text.\n",
                ),
                (
                    ".canons/diff-only.canon.md",
                    "---\ninspect:\n  - diff\n---\nDelta canons MUST inspect diff.\n",
                ),
                (
                    ".canons/optional-diff-and-title.canon.md",
                    "---\ninspect:\n  - diff?\n  - pr_title?\n---\nOptional diff canons MUST prune when neither plane is present.\n",
                ),
                (
                    ".canons/pr-title-only.canon.md",
                    "---\ninspect:\n  - pr_title\n---\nPR titles MUST be concise.\n",
                ),
            ] {
                ws.canons.insert(
                    path.to_string(),
                    crate::canon::parse_canon(
                        raw,
                        &crate::canon::ParseCanonOptions::with_source_ref(path),
                    )
                    .unwrap(),
                );
            }
            ws
        }

        fn make_modified_diff(path: &str) -> FileArtifact {
            FileArtifact {
                path: path.to_string(),
                status: FileChangeStatus::Modified,
                previous_path: None,
                lines_added: 1,
                lines_deleted: 0,
                patch: Some("@@ -1,1 +1,1 @@\n-old\n+new".to_string()),
                patch_omission_reason: None,
                content: None,
                content_omission_reason: None,
            }
        }

        #[test]
        fn test_file_text_vs_diff_on_diff_and_snapshot_filings() {
            let ws = file_text_vs_diff_test_workspace();
            let opts = DiscoverOptions {
                include_standard_canons: false,
                ..DiscoverOptions::default()
            };

            let mut diff_map = BTreeMap::new();
            diff_map.insert(
                "src/diff_file.rs".to_string(),
                make_modified_diff("src/diff_file.rs"),
            );
            let diff_disc = execute_discover(
                &opts,
                Caseload::new().with_intake(CaseloadIntake {
                    diffs: diff_map,
                    ..CaseloadIntake::default()
                }),
                &ws,
            )
            .unwrap()
            .discovery
            .unwrap();
            assert_eq!(
                diff_disc.candidate_canons,
                vec![
                    ".canons/default-plane.canon.md".to_string(),
                    ".canons/diff-only.canon.md".to_string(),
                    ".canons/file-text-only.canon.md".to_string(),
                    ".canons/optional-diff-and-title.canon.md".to_string(),
                ]
            );

            let snap_disc = execute_discover(
                &opts,
                Caseload::new().with_intake(CaseloadIntake {
                    target_paths: vec!["src/snapshot_file.rs".to_string()],
                    ..CaseloadIntake::default()
                }),
                &ws,
            )
            .unwrap()
            .discovery
            .unwrap();
            assert_eq!(
                snap_disc.candidate_canons,
                vec![
                    ".canons/default-plane.canon.md".to_string(),
                    ".canons/file-text-only.canon.md".to_string(),
                ]
            );

            let snap_title_disc = execute_discover(
                &opts,
                Caseload::new().with_intake(CaseloadIntake {
                    target_paths: vec!["src/snapshot_file.rs".to_string()],
                    pr_title: Some("feat: snapshot check".to_string()),
                    ..CaseloadIntake::default()
                }),
                &ws,
            )
            .unwrap()
            .discovery
            .unwrap();
            assert_eq!(
                snap_title_disc.candidate_canons,
                vec![
                    ".canons/default-plane.canon.md".to_string(),
                    ".canons/file-text-only.canon.md".to_string(),
                    ".canons/optional-diff-and-title.canon.md".to_string(),
                    ".canons/pr-title-only.canon.md".to_string(),
                ]
            );
            assert_eq!(
                snap_title_disc
                    .triggers_join
                    .get(".canons/optional-diff-and-title.canon.md")
                    .unwrap(),
                &vec!["pr_title".to_string()]
            );
        }

        #[test]
        fn test_file_text_vs_diff_on_mixed_and_metadata_only_filings() {
            let ws = file_text_vs_diff_test_workspace();
            let opts = DiscoverOptions {
                include_standard_canons: false,
                ..DiscoverOptions::default()
            };

            let mut diff_map = BTreeMap::new();
            diff_map.insert(
                "src/diff_file.rs".to_string(),
                make_modified_diff("src/diff_file.rs"),
            );
            let mixed_disc = execute_discover(
                &opts,
                Caseload::new().with_intake(CaseloadIntake {
                    diffs: diff_map,
                    target_paths: vec!["src/snapshot_file.rs".to_string()],
                    ..CaseloadIntake::default()
                }),
                &ws,
            )
            .unwrap()
            .discovery
            .unwrap();
            assert_eq!(
                mixed_disc
                    .triggers_join
                    .get(".canons/file-text-only.canon.md")
                    .unwrap(),
                &vec![
                    "src/diff_file.rs".to_string(),
                    "src/snapshot_file.rs".to_string(),
                ]
            );
            assert_eq!(
                mixed_disc
                    .triggers_join
                    .get(".canons/diff-only.canon.md")
                    .unwrap(),
                &vec!["src/diff_file.rs".to_string()]
            );

            let meta_disc = execute_discover(
                &opts,
                Caseload::new().with_intake(CaseloadIntake {
                    pr_title: Some("feat: metadata only".to_string()),
                    ..CaseloadIntake::default()
                }),
                &ws,
            )
            .unwrap()
            .discovery
            .unwrap();
            assert_eq!(
                meta_disc.candidate_canons,
                vec![
                    ".canons/optional-diff-and-title.canon.md".to_string(),
                    ".canons/pr-title-only.canon.md".to_string(),
                ]
            );
        }

        #[test]
        fn test_inline_canon_isolation_policy_bypass_and_composition() {
            let ws = WorkspaceSnapshot::new()
                .with_file("src/lib.rs")
                .with_file("scripts/run.py")
                .with_policy_file(
                    ".canons/policy-chains.yaml",
                    "canon-policy-chain:\n  - deny: all\n",
                )
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: \"**/*.rs\"\n---\nWorkspace rule MUST hold.",
                    &ParseCanonOptions::with_source_ref(".canons/ws-rule.canon.md"),
                )
                .with_standard();

            let intake = CaseloadIntake {
                target_paths: vec!["src/lib.rs".to_string()],
                ..CaseloadIntake::default()
            };

            // 1. Isolated inline canon (filename-only, empty body): excludes workspace & builtins,
            //    bypasses `deny: all` policy, and records raw source in `inline_canons`.
            let mut inline_map = BTreeMap::new();
            inline_map.insert("inline:avoid-eval".to_string(), String::new());
            let isolated = execute_discover(
                &DiscoverOptions {
                    all_canons: false,
                    canon_patterns: Vec::new(),
                    include_standard_canons: false,
                    include_workspace_canons: false,
                    inline_canons: inline_map.clone(),
                },
                Caseload::new().with_intake(intake.clone()),
                &ws,
            )
            .expect("isolated inline discover")
            .discovery
            .expect("discovery");
            assert_eq!(
                isolated.candidate_canons,
                vec!["inline:avoid-eval".to_string()]
            );
            assert_eq!(isolated.inline_canons, inline_map);
            assert!(!ws.existing_files.contains("inline:avoid-eval"));

            // 2. Additive composition with explicit `--canon` selector
            let composed = execute_discover(
                &DiscoverOptions {
                    all_canons: false,
                    canon_patterns: vec![".canons/ws-rule.canon.md".to_string()],
                    include_standard_canons: false,
                    include_workspace_canons: true,
                    inline_canons: inline_map,
                },
                Caseload::new().with_intake(intake.clone()),
                &ws,
            )
            .expect("composed inline + workspace discover")
            .discovery
            .expect("discovery");
            assert_eq!(
                composed.candidate_canons,
                vec![
                    ".canons/ws-rule.canon.md".to_string(),
                    "inline:avoid-eval".to_string(),
                ]
            );

            // 3. Inline canon with frontmatter `triggers:` respects glob matching
            let mut py_inline = BTreeMap::new();
            py_inline.insert(
                "inline:py-only".to_string(),
                "---\ntrigger-policy-chain:\n  - allow: \"**/*.py\"\n---\nPython scripts MUST declare types."
                    .to_string(),
            );
            let rs_only = execute_discover(
                &DiscoverOptions {
                    all_canons: false,
                    canon_patterns: Vec::new(),
                    include_standard_canons: false,
                    include_workspace_canons: false,
                    inline_canons: py_inline.clone(),
                },
                Caseload::new().with_intake(intake),
                &ws,
            )
            .expect("py inline on rs file")
            .discovery
            .expect("discovery");
            assert!(rs_only.candidate_canons.is_empty());
            assert!(rs_only.inline_canons.is_empty());

            let py_intake = CaseloadIntake {
                target_paths: vec!["scripts/run.py".to_string()],
                ..CaseloadIntake::default()
            };
            let py_matched = execute_discover(
                &DiscoverOptions {
                    all_canons: false,
                    canon_patterns: Vec::new(),
                    include_standard_canons: false,
                    include_workspace_canons: false,
                    inline_canons: py_inline,
                },
                Caseload::new().with_intake(py_intake),
                &ws,
            )
            .expect("py inline on py file")
            .discovery
            .expect("discovery");
            assert_eq!(
                py_matched.candidate_canons,
                vec!["inline:py-only".to_string()]
            );
            assert!(py_matched.inline_canons.contains_key("inline:py-only"));
        }

        #[test]
        fn test_trigger_policy_chain_first_match_wins_and_scope_containment() {
            let ws = WorkspaceSnapshot::new()
                .with_file("src/app.ts")
                .with_file("src/app.test.ts")
                .with_file("src/test/helper.ts")
                .with_file("src/readme.md")
                .with_file("packages/ui/src/Button.tsx")
                .with_file("packages/ui/src/Button.spec.tsx")
                .with_canon_markdown(
                    "\
---
trigger-policy-chain:
  - deny: \"**/test/**\"
  - deny: \"**/*.{test,spec}.ts\"
  - allow: \"**/*.ts\"
---
Production TypeScript MUST avoid console.log.",
                    &ParseCanonOptions::with_source_ref(".canons/ts/no-console.canon.md"),
                )
                .with_canon_markdown(
                    "\
---
trigger-policy-chain:
  - deny: \"**/*.spec.tsx\"
  - allow: \"src/**/*.tsx\"
---
UI components MUST use design tokens.",
                    &ParseCanonOptions::with_source_ref("packages/ui/.canons/ui-tokens.canon.md"),
                );

            let disc = execute_discover(
                &DiscoverOptions {
                    include_standard_canons: false,
                    ..DiscoverOptions::default()
                },
                Caseload::new().with_intake(CaseloadIntake {
                    target_paths: vec![
                        "src/app.ts".to_string(),
                        "src/app.test.ts".to_string(),
                        "src/test/helper.ts".to_string(),
                        "src/readme.md".to_string(),
                        "packages/ui/src/Button.tsx".to_string(),
                        "packages/ui/src/Button.spec.tsx".to_string(),
                    ],
                    ..CaseloadIntake::default()
                }),
                &ws,
            )
            .expect("discover")
            .discovery
            .expect("discovery");

            // Root TS canon admits only src/app.ts (denies test dir & .test.ts; implicit deny on .md and .tsx)
            assert_eq!(
                disc.triggers_join.get(".canons/ts/no-console.canon.md"),
                Some(&vec!["src/app.ts".to_string()])
            );
            // Scoped UI canon evaluates scope-relative patterns and admits only packages/ui/src/Button.tsx
            assert_eq!(
                disc.triggers_join
                    .get("packages/ui/.canons/ui-tokens.canon.md"),
                Some(&vec!["packages/ui/src/Button.tsx".to_string()])
            );
            assert_eq!(disc.corpus_count, Some(2));
        }

        #[test]
        fn test_discover_persists_corpus_count_across_triggered_and_all_canons() {
            let ws = WorkspaceSnapshot::default()
                .with_file("src/app.rs")
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: \"**/*.rs\"\n---\nRust rule.",
                    &ParseCanonOptions::with_source_ref(".canons/rust.canon.md"),
                )
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: \"**/*.py\"\n---\nPython rule.",
                    &ParseCanonOptions::with_source_ref(".canons/python.canon.md"),
                );

            let triggered = execute_discover(
                &DiscoverOptions {
                    include_standard_canons: false,
                    ..DiscoverOptions::default()
                },
                Caseload::new().with_intake(CaseloadIntake {
                    target_paths: vec!["src/app.rs".to_string()],
                    ..CaseloadIntake::default()
                }),
                &ws,
            )
            .expect("triggered discover")
            .discovery
            .expect("discovery");
            assert_eq!(triggered.corpus_count, Some(2));
            assert_eq!(triggered.candidate_canons, vec![".canons/rust.canon.md"]);

            let all = execute_discover(
                &DiscoverOptions {
                    all_canons: true,
                    include_standard_canons: false,
                    ..DiscoverOptions::default()
                },
                Caseload::new(),
                &ws,
            )
            .expect("all-canons discover")
            .discovery
            .expect("discovery");
            assert_eq!(all.corpus_count, Some(2));
            assert_eq!(all.candidate_canons.len(), 2);
        }

        #[test]
        fn test_scoped_file_types_downward_inheritance_sibling_isolation_and_base_trust_boundary() {
            let ws = WorkspaceSnapshot::new()
                .with_file_type_file(
                    ".canons/file-types.yaml",
                    "file-types:\n  repo-idl:\n    - allow: \"**/*.proto\"\n  pkg-gen:\n    - allow: \"packages/*/gen/**\"\n",
                )
                .with_file_type_file(
                    "packages/api/.canons/file-types.yaml",
                    "file-types:\n  api-gen:\n    - allow: \"gen/**\"\n",
                )
                .with_file(".canons/security/file-types.yaml")
                .with_file("packages/api/gen/v1.pb.go")
                .with_file("packages/api/v2/service.proto")
                .with_file("packages/web/gen/v1.pb.go")
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: api-gen\n---\nRoot canon MUST NOT see child file-type.",
                    &ParseCanonOptions::with_source_ref(".canons/root-bad-ref.canon.md"),
                )
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: [api-gen, pkg-gen]\n---\nAPI generated files MUST be checked.",
                    &ParseCanonOptions::with_source_ref("packages/api/.canons/api-gen.canon.md"),
                )
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: repo-idl\n---\nV2 proto files MUST be checked.",
                    &ParseCanonOptions::with_source_ref(
                        "packages/api/v2/.canons/v2-proto.canon.md",
                    ),
                )
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: api-gen\n---\nWeb canon MUST NOT see sibling api-gen.",
                    &ParseCanonOptions::with_source_ref("packages/web/.canons/web-bad-ref.canon.md"),
                );

            // Simulate an untrusted PR diff under --workspace-state base attempting to inject
            // a malicious root .canons/file-types.yaml shadowing `rust`.
            let mut diffs = BTreeMap::new();
            diffs.insert(
                ".canons/file-types.yaml".to_string(),
                FileArtifact {
                    path: ".canons/file-types.yaml".to_string(),
                    status: FileChangeStatus::Modified,
                    previous_path: None,
                    lines_added: 3,
                    lines_deleted: 0,
                    patch: Some(
                        "@@ -1 +1,3 @@\n+file-types:\n+  rust:\n+    - deny: all\n".to_string(),
                    ),
                    patch_omission_reason: None,
                    content: Some("file-types:\n  rust:\n    - deny: all\n".to_string()),
                    content_omission_reason: None,
                },
            );
            let intake = CaseloadIntake {
                workspace_state: WorkspaceState::Base,
                target_paths: vec![
                    "packages/api/gen/v1.pb.go".to_string(),
                    "packages/api/v2/service.proto".to_string(),
                    "packages/web/gen/v1.pb.go".to_string(),
                ],
                diffs,
                ..CaseloadIntake::default()
            };

            let disc = execute_discover(
                &DiscoverOptions {
                    include_standard_canons: false,
                    ..DiscoverOptions::default()
                },
                Caseload::new().with_intake(intake),
                &ws,
            )
            .expect("trusted base file-types.yaml must ignore untrusted diff overlay")
            .discovery
            .expect("discovery");

            // Nested .canons/security/file-types.yaml is excluded from provenance
            assert_eq!(
                disc.file_type_files,
                vec![
                    ".canons/file-types.yaml".to_string(),
                    "packages/api/.canons/file-types.yaml".to_string(),
                ]
            );
            // Only packages/api and packages/api/v2 canons match; root and sibling web cannot see api-gen
            assert_eq!(
                disc.candidate_canons,
                vec![
                    "packages/api/.canons/api-gen.canon.md".to_string(),
                    "packages/api/v2/.canons/v2-proto.canon.md".to_string(),
                ]
            );
            assert_eq!(
                disc.triggers_join
                    .get("packages/api/.canons/api-gen.canon.md")
                    .unwrap(),
                &vec!["packages/api/gen/v1.pb.go".to_string()]
            );
            assert_eq!(
                disc.triggers_join
                    .get("packages/api/v2/.canons/v2-proto.canon.md")
                    .unwrap(),
                &vec!["packages/api/v2/service.proto".to_string()]
            );
        }
    }
}
