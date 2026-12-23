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

//! Core domain execution engine and static canon linter for the `validate` Caseload DAG stage (`docs/architecture/nodes/validate.md`).

mod rules_body;
mod rules_directives;
mod rules_frontmatter;
mod rules_globs;
mod rules_links;
mod rules_policy_chain;
mod rules_trigger_chain;
mod rules_workspace;
mod trigger_occlusion;

use crate::canon::{
    Canon, CanonSourceKind, DEFAULT_FALLBACK_ID, ParseCanonOptions, derive_id,
    extract_frontmatter_from_tokens, parse_body_from_tokens, resolve_source_info, tokenize_canon,
};
use crate::caseload::{
    AnnotationLevel, Caseload, CaseloadValidation, CodeAnnotation, ValidationOutcome,
    ValidationResult, ValidationSubjectKind,
};
use crate::discover::{DiscoverError, WorkspaceSnapshot};
use crate::policy::{
    FileTypeCatalog, SemanticClassCatalog, WorkspaceFileTypeRegistry,
    WorkspaceSemanticClassRegistry,
};
use rules_body::lint_body;
use rules_frontmatter::{annotation_from_parse_error, lint_frontmatter};
use rules_workspace::{
    check_no_non_canon_files, check_valid_reference_targets, extract_reference_patterns,
};
use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

/// Domain input parameters for executing the `validate` pipeline stage.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ValidateOptions {
    /// Optional maximum total warning threshold before `has_errors` transitions to `true` (`--max-warnings <n>`).
    pub max_warnings: Option<usize>,
}

/// Domain errors produced during `validate` execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidateError {
    /// Invoked without `caseload.discovery` populated upstream.
    MissingDiscovery,
    /// Workspace or canon file read/discovery error.
    Discover(DiscoverError),
}

impl fmt::Display for ValidateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingDiscovery => write!(
                f,
                "No filing source or canon scope provided for `validate`.\n  \
                 Hint: Pass `--all-canons` to validate the entire repository corpus, \
                 or provide a diff (`--diff -`) or target files to validate triggered canons."
            ),
            Self::Discover(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for ValidateError {}

impl From<DiscoverError> for ValidateError {
    fn from(err: DiscoverError) -> Self {
        Self::Discover(err)
    }
}

/// Pure static linter that evaluates a single Canon Markdown document in-memory against the
/// built-in `file-type:` catalog and returns structured [`ValidationResult`] with deterministically
/// sorted [`CodeAnnotation`]s.
///
/// Strictly pure with zero filesystem or network I/O side effects.
pub fn lint_canon_source(raw_content: &str, options: &ParseCanonOptions) -> ValidationResult {
    lint_canon_source_with_catalog(raw_content, options, FileTypeCatalog::embedded())
}

/// Pure static linter that evaluates a single Canon Markdown document in-memory against a resolved
/// [`FileTypeCatalog`] (merging built-ins with any visible `<scope>/.canons/file-types.yaml`) and
/// the built-in [`SemanticClassCatalog`].
pub fn lint_canon_source_with_catalog(
    raw_content: &str,
    options: &ParseCanonOptions,
    catalog: &FileTypeCatalog,
) -> ValidationResult {
    lint_canon_source_with_catalogs(
        raw_content,
        options,
        catalog,
        SemanticClassCatalog::embedded(),
        None,
    )
}

/// Pure static linter that evaluates a single Canon Markdown document in-memory against resolved
/// [`FileTypeCatalog`] and [`SemanticClassCatalog`] instances.
///
/// When `semantic_registry` is `Some`, unknown `semantic-class:` diagnostics include a note
/// identifying any non-visible workspace `<scope>/.canons/semantic-classes.yaml` file that defines
/// the slug; when `None`, cross-scope visibility notes are omitted.
pub fn lint_canon_source_with_catalogs(
    raw_content: &str,
    options: &ParseCanonOptions,
    catalog: &FileTypeCatalog,
    semantic_catalog: &SemanticClassCatalog,
    semantic_registry: Option<&WorkspaceSemanticClassRegistry>,
) -> ValidationResult {
    let source_info = options.source_ref.as_deref().and_then(resolve_source_info);
    let path = source_info
        .as_ref()
        .map(|s| s.source_ref.as_str())
        .or(options.source_ref.as_deref())
        .unwrap_or("<memory>");

    let effective_scope = options
        .scope
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.replace('\\', "/").trim_matches('/').to_string())
        .or_else(|| {
            source_info
                .as_ref()
                .and_then(|s| s.scope.as_ref().map(|sc| sc.0.clone()))
        });

    let mut diagnostics = Vec::new();

    let tokens = match tokenize_canon(raw_content) {
        Ok(t) => t,
        Err(err) => {
            diagnostics.push(annotation_from_parse_error(path, &err));
            return finalize_metadata(ValidationSubjectKind::Canon, diagnostics, false);
        }
    };

    let extracted_opt = match extract_frontmatter_from_tokens(&tokens) {
        Ok(ext) => {
            lint_frontmatter(
                path,
                source_info.as_ref(),
                effective_scope.as_deref(),
                &ext,
                catalog,
                semantic_catalog,
                semantic_registry,
                &mut diagnostics,
            );
            Some(ext)
        }
        Err(err) => {
            diagnostics.push(annotation_from_parse_error(path, &err));
            None
        }
    };

    let body = parse_body_from_tokens(&tokens);
    let derived_id = derive_id(
        extracted_opt.as_ref().and_then(|e| e.frontmatter.get("id")),
        source_info.as_ref(),
    );

    if body.invariant.trim().is_empty() && derived_id == DEFAULT_FALLBACK_ID {
        diagnostics.push(CodeAnnotation {
            path: path.to_string(),
            start_line: 1,
            end_line: 1,
            start_column: Some(1),
            end_column: Some(1),
            annotation_level: AnnotationLevel::Failure,
            message: "Canon is missing both a body invariant statement and a derivable identifier."
                .to_string(),
            title: Some("non-empty-invariant".to_string()),
        });
    }

    let references = extract_reference_patterns(extracted_opt.as_ref());
    lint_body(
        path,
        source_info.as_ref(),
        effective_scope.as_deref(),
        &references,
        &tokens,
        &body,
        &mut diagnostics,
    );
    finalize_metadata(ValidationSubjectKind::Canon, diagnostics, false)
}

type DuplicateIdMap = BTreeMap<
    (
        Option<crate::canon::CanonSourceKind>,
        Option<String>,
        String,
    ),
    Vec<String>,
>;

fn validate_candidate_canon(
    canon_ref: &str,
    workspace: &WorkspaceSnapshot,
    file_type_registry: &WorkspaceFileTypeRegistry,
    semantic_class_registry: &WorkspaceSemanticClassRegistry,
    duplicate_id_map: &DuplicateIdMap,
) -> Vec<CodeAnnotation> {
    let mut diagnostics = if let Some(canon) = workspace.canons.get(canon_ref) {
        let parse_opts = ParseCanonOptions {
            source_ref: Some(canon_ref.to_string()),
            scope: canon.scope.clone(),
        };
        let catalog = file_type_registry.catalog_for_canon(canon);
        let semantic_catalog = semantic_class_registry.catalog_for_canon(canon);
        let mut meta = lint_canon_source_with_catalogs(
            &canon.raw_content,
            &parse_opts,
            catalog,
            semantic_catalog,
            Some(semantic_class_registry),
        );
        let scope_key = (
            canon.source_kind.clone(),
            canon.scope.clone(),
            canon.id.clone(),
        );
        if let Some(colliding_paths) = duplicate_id_map.get(&scope_key)
            && colliding_paths.len() > 1
        {
            let others: Vec<&str> = colliding_paths
                .iter()
                .map(String::as_str)
                .filter(|&p| p != canon_ref)
                .collect();
            meta.diagnostics.push(CodeAnnotation {
                path: canon_ref.to_string(),
                start_line: 1,
                end_line: 1,
                start_column: Some(1),
                end_column: Some(1),
                annotation_level: AnnotationLevel::Failure,
                message: format!(
                    "Duplicate canon id '{}' within scope; conflicts with: {}.",
                    canon.id,
                    others.join(", ")
                ),
                title: Some("duplicate-canon-id".to_string()),
            });
        }
        check_valid_reference_targets(canon_ref, canon, workspace, &mut meta.diagnostics);
        meta.diagnostics
    } else {
        vec![CodeAnnotation {
            path: canon_ref.to_string(),
            start_line: 1,
            end_line: 1,
            start_column: Some(1),
            end_column: Some(1),
            annotation_level: AnnotationLevel::Failure,
            message: format!("Candidate canon file not found in workspace: '{canon_ref}'."),
            title: Some("file-not-found".to_string()),
        }]
    };
    sort_diagnostics(&mut diagnostics);
    diagnostics
}

/// Executes the pure `validate` domain stage over `caseload.discovery.candidate_canons` and
/// `caseload.discovery.policy_files` against an in-memory [`WorkspaceSnapshot`].
pub fn execute_validate(
    options: &ValidateOptions,
    caseload: Caseload,
    workspace: &WorkspaceSnapshot,
) -> Result<Caseload, ValidateError> {
    if caseload.validation.is_some() && options.max_warnings.is_none() {
        return Ok(caseload);
    }

    let discovery = caseload
        .discovery
        .as_ref()
        .ok_or(ValidateError::MissingDiscovery)?;

    let file_type_registry = WorkspaceFileTypeRegistry::compile(&workspace.file_type_files)
        .map_err(DiscoverError::from)?;
    let semantic_class_registry =
        WorkspaceSemanticClassRegistry::compile(&workspace.semantic_class_files)
            .map_err(DiscoverError::from)?;
    let duplicate_id_map = build_scope_id_collision_map(&workspace.canons);

    let mut raw_results: BTreeMap<String, (ValidationSubjectKind, Vec<CodeAnnotation>)> =
        BTreeMap::new();
    let mut total_warnings = 0usize;
    let mut any_errors = false;

    for canon_ref in &discovery.candidate_canons {
        let diagnostics = validate_candidate_canon(
            canon_ref,
            workspace,
            &file_type_registry,
            &semantic_class_registry,
            &duplicate_id_map,
        );
        for d in &diagnostics {
            match d.annotation_level {
                AnnotationLevel::Failure => any_errors = true,
                AnnotationLevel::Warning => total_warnings += 1,
                AnnotationLevel::Notice => {}
            }
        }
        raw_results.insert(
            canon_ref.clone(),
            (ValidationSubjectKind::Canon, diagnostics),
        );
    }

    lint_discovered_policy_files(
        &discovery.policy_files,
        workspace,
        &mut raw_results,
        &mut any_errors,
        &mut total_warnings,
    );

    check_no_non_canon_files(discovery, workspace, &mut raw_results, &mut total_warnings);

    let warnings_exceeded = options.max_warnings.is_some_and(|max| total_warnings > max);
    let has_errors = any_errors || warnings_exceeded;

    let results = raw_results
        .into_iter()
        .map(|(subject_ref, (kind, diagnostics))| {
            let meta = finalize_metadata(kind, diagnostics, warnings_exceeded);
            (subject_ref, meta)
        })
        .collect();

    let validation = CaseloadValidation {
        results,
        has_errors,
    };

    Ok(caseload.with_validation(validation))
}

/// Materializes candidate canons from `workspace_root` on disk and executes [`execute_validate`].
pub fn execute_validate_on_disk(
    options: &ValidateOptions,
    caseload: Caseload,
    workspace_root: &Path,
) -> Result<Caseload, ValidateError> {
    if caseload.validation.is_some() && options.max_warnings.is_none() {
        return Ok(caseload);
    }

    let discovery = caseload
        .discovery
        .as_ref()
        .ok_or(ValidateError::MissingDiscovery)?;

    let mut snapshot = WorkspaceSnapshot::from_disk(workspace_root, &[])?;
    snapshot.backfill_inline_canons(&discovery.inline_canons);

    // Ensure any explicit candidate canon ref (standard:*, extended:*, or workspace path) is loaded
    for canon_ref in &discovery.candidate_canons {
        snapshot.backfill_canon_ref(workspace_root, canon_ref);
    }

    execute_validate(options, caseload, &snapshot)
}

fn lint_discovered_policy_files(
    policy_files: &[String],
    workspace: &WorkspaceSnapshot,
    raw_results: &mut BTreeMap<String, (ValidationSubjectKind, Vec<CodeAnnotation>)>,
    any_errors: &mut bool,
    total_warnings: &mut usize,
) {
    for policy_path in policy_files {
        let mut diagnostics = if let Some(raw_yaml) = workspace.policy_files.get(policy_path) {
            rules_policy_chain::lint_policy_file_source(policy_path, raw_yaml)
        } else {
            Vec::new()
        };
        sort_diagnostics(&mut diagnostics);
        for d in &diagnostics {
            match d.annotation_level {
                AnnotationLevel::Failure => *any_errors = true,
                AnnotationLevel::Warning => *total_warnings += 1,
                AnnotationLevel::Notice => {}
            }
        }
        raw_results.insert(
            policy_path.clone(),
            (ValidationSubjectKind::Policy, diagnostics),
        );
    }
}

type ScopeIdKey = (Option<CanonSourceKind>, Option<String>, String);

fn build_scope_id_collision_map(
    canons: &BTreeMap<String, Canon>,
) -> BTreeMap<ScopeIdKey, Vec<String>> {
    let mut map: BTreeMap<ScopeIdKey, Vec<String>> = BTreeMap::new();
    for (path, canon) in canons {
        map.entry((
            canon.source_kind.clone(),
            canon.scope.clone(),
            canon.id.clone(),
        ))
        .or_default()
        .push(path.clone());
    }
    map
}

fn sort_diagnostics(diagnostics: &mut [CodeAnnotation]) {
    diagnostics.sort_by(|a, b| {
        a.start_line
            .cmp(&b.start_line)
            .then_with(|| {
                a.start_column
                    .unwrap_or(0)
                    .cmp(&b.start_column.unwrap_or(0))
            })
            .then_with(|| {
                a.title
                    .as_deref()
                    .unwrap_or("")
                    .cmp(b.title.as_deref().unwrap_or(""))
            })
            .then_with(|| a.message.cmp(&b.message))
    });
}

fn finalize_metadata(
    kind: ValidationSubjectKind,
    mut diagnostics: Vec<CodeAnnotation>,
    warnings_exceeded: bool,
) -> ValidationResult {
    sort_diagnostics(&mut diagnostics);
    let mut warning_count = 0usize;
    let mut error_count = 0usize;

    for diag in &diagnostics {
        match diag.annotation_level {
            AnnotationLevel::Failure => error_count += 1,
            AnnotationLevel::Warning => warning_count += 1,
            AnnotationLevel::Notice => {}
        }
    }

    let failed = error_count > 0 || (warnings_exceeded && warning_count > 0);
    let result = if failed {
        ValidationOutcome::Fail
    } else {
        ValidationOutcome::Pass
    };

    ValidationResult {
        kind,
        result,
        warning_count,
        error_count,
        diagnostics,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caseload::{ActiveExhibits, CaseloadDiscovery, DiscoveryMode};

    mod frontmatter_linting {
        use super::*;

        #[test]
        fn test_valid_canon_passes_with_zero_diagnostics() {
            let raw = "\
---
trigger-policy-chain:
  - deny: \"**/test/**\"
  - allow: \"src/**/*.rs\"
inspect:
  - diff
tags:
  - rust
---
# Modules Must Document Public Items

All public items MUST include rustdoc comments.

Rationale: Documentation prevents API misuse.

**Remediation:** Add `///` doc comments to exported functions and types.";

            let meta = lint_canon_source(
                raw,
                &ParseCanonOptions::with_source_ref(
                    ".canons/rust/modules-must-document-public-items.md",
                ),
            );
            assert_eq!(meta.result, ValidationOutcome::Pass);
            assert_eq!(meta.error_count, 0);
            assert_eq!(meta.warning_count, 0);
            assert!(meta.diagnostics.is_empty());
        }

        #[test]
        fn test_flags_malformed_yaml_and_unclosed_frontmatter() {
            let unclosed = "---\ntriggers:\n  - \"src/**\"\n# Missing closing delimiter";
            let meta_unclosed = lint_canon_source(
                unclosed,
                &ParseCanonOptions::with_source_ref(".canons/rule-must-work.md"),
            );
            assert_eq!(meta_unclosed.result, ValidationOutcome::Fail);
            assert_eq!(meta_unclosed.error_count, 1);
            assert_eq!(
                meta_unclosed.diagnostics[0].title.as_deref(),
                Some("valid-yaml-frontmatter")
            );
            assert_eq!(meta_unclosed.diagnostics[0].start_line, 1);

            let bad_yaml = "---\ntriggers: [unclosed\n---\nItems MUST pass.";
            let meta_bad = lint_canon_source(
                bad_yaml,
                &ParseCanonOptions::with_source_ref(".canons/rule-must-work.md"),
            );
            assert_eq!(meta_bad.result, ValidationOutcome::Fail);
            assert_eq!(
                meta_bad.diagnostics[0].title.as_deref(),
                Some("valid-yaml-frontmatter")
            );
        }

        #[test]
        fn test_flags_unrecognized_keys_and_invalid_types() {
            let raw = "\
---
id: 123
unknown_key: true
inspect:
  - invalid_plane
exists: 42
---
Items MUST be valid.";

            let meta = lint_canon_source(
                raw,
                &ParseCanonOptions::with_source_ref(".canons/items-must-be-valid.md"),
            );
            assert_eq!(meta.result, ValidationOutcome::Fail);
            assert_eq!(meta.error_count, 3); // id type, inspect token, exists type
            assert_eq!(meta.warning_count, 1); // unknown_key
            let inspect_err = meta
                .diagnostics
                .iter()
                .find(|d| d.message.contains("Invalid inspect token"))
                .expect("invalid inspect token diagnostic");
            assert!(inspect_err.message.contains("file_text"));
            assert!(inspect_err.message.contains("inspect: [file_text]"));

            let valid_file_text = "\
---
inspect:
  - file_text
  - pr_title?
---
Items MUST be valid.";
            let ok_meta = lint_canon_source(
                valid_file_text,
                &ParseCanonOptions::with_source_ref(".canons/items-must-be-valid.md"),
            );
            assert_eq!(ok_meta.result, ValidationOutcome::Pass);
            assert_eq!(ok_meta.error_count, 0);
            assert_eq!(ok_meta.warning_count, 0);
        }

        #[test]
        fn test_flags_scope_containment_and_exists_glob_errors() {
            let raw = "\
---
trigger-policy-chain:
  - allow: \"../outside.rs\"
  - allow: \"/abs/path.rs\"
  - allow: \"src/**/*.rs\"
exists:
  - \"src/[unclosed.rs\"
---
Scoped items MUST stay inside scope.";

            let meta = lint_canon_source(
                raw,
                &ParseCanonOptions::with_source_ref(
                    "packages/ui/.canons/scoped-items-must-stay.md",
                ),
            );
            assert_eq!(meta.result, ValidationOutcome::Fail);
            assert_eq!(meta.error_count, 3);
            let titles: Vec<&str> = meta
                .diagnostics
                .iter()
                .filter_map(|d| d.title.as_deref())
                .collect();
            assert_eq!(
                titles.iter().filter(|&&t| t == "scope-containment").count(),
                2
            );
            assert!(titles.contains(&"exists-patterns"));
        }

        #[test]
        fn test_flags_negated_file_stems_and_divergent_ids() {
            let raw = "\
---
id: custom-must-not-diverge
---
Items MUST omit negated modal stems.";

            let meta = lint_canon_source(
                raw,
                &ParseCanonOptions::with_source_ref(".canons/items-must-not-diverge.md"),
            );
            assert_eq!(meta.error_count, 0);
            assert_eq!(meta.warning_count, 3); // no-negated-file-stems, id-matches-filename, no-negated-ids
        }

        #[test]
        fn test_x_extension_fields_exempt_from_unrecognized_keys_but_checked_for_duplicates() {
            let valid_raw = "\
---
x-owner: \"@platform\"
x-presets:
  - recommended
trigger-policy-chain:
  - allow: \"src/**/*.rs\"
---
Items MUST be valid.";

            let opts = ParseCanonOptions::with_source_ref(".canons/items-must-be-valid.canon.md");
            let meta = lint_canon_source(valid_raw, &opts);
            assert_eq!(meta.error_count, 0);
            assert_eq!(meta.warning_count, 0, "{:?}", meta.diagnostics);

            // Verify x-* keys are not leaked into parsed Canon normalized fields
            let parsed = crate::canon::parse_canon(valid_raw, &opts).expect("parse_canon");
            assert_eq!(parsed.id, "items-must-be-valid");
            assert!(parsed.tags.is_empty());

            // Bare `x-` and duplicate `x-*` must still warn
            let bad_raw = "\
---
x-: true
x-owner: \"@a\"
x-owner: \"@b\"
---
Items MUST be valid.";
            let bad_meta = lint_canon_source(bad_raw, &opts);
            let titles: Vec<&str> = bad_meta
                .diagnostics
                .iter()
                .filter_map(|d| d.title.as_deref())
                .collect();
            assert!(titles.contains(&"no-unrecognized-keys"), "{titles:?}");
            assert!(titles.contains(&"duplicate-frontmatter-keys"), "{titles:?}");
        }

        #[test]
        fn test_prefer_brace_alternation_and_glob_hygiene() {
            let uncollapsed = "\
---
trigger-policy-chain:
  - allow: \"**/*.go\"
  - allow: \"**/*.rs\"
  - allow: \"**/*.ts\"
---
Items MUST be valid.";
            let meta = lint_canon_source(
                uncollapsed,
                &ParseCanonOptions::with_source_ref(".canons/items-must-be-valid.canon.md"),
            );
            assert!(
                meta.diagnostics.iter().any(|d| {
                    d.title.as_deref() == Some("prefer-brace-alternation")
                        && d.message.contains("**/*.{go,rs,ts}")
                }),
                "{:?}",
                meta.diagnostics
            );

            // Two literal filenames should NOT trigger prefer-brace-alternation
            let two_literals = "\
---
trigger-policy-chain:
  - allow: \"README.md\"
  - allow: \"SPEC.md\"
---
Items MUST be valid.";
            let two_meta = lint_canon_source(
                two_literals,
                &ParseCanonOptions::with_source_ref(".canons/items-must-be-valid.canon.md"),
            );
            assert_eq!(two_meta.warning_count, 0, "{:?}", two_meta.diagnostics);

            // Three literal sibling filenames SHOULD trigger prefer-brace-alternation
            let three_literals = "\
---
trigger-policy-chain:
  - allow: \"AGENTS.md\"
  - allow: \"README.md\"
  - allow: \"SPEC.md\"
---
Items MUST be valid.";
            let three_meta = lint_canon_source(
                three_literals,
                &ParseCanonOptions::with_source_ref(".canons/items-must-be-valid.canon.md"),
            );
            assert!(
                three_meta.diagnostics.iter().any(|d| {
                    d.title.as_deref() == Some("prefer-brace-alternation")
                        && d.message.contains("{AGENTS,README,SPEC}.md")
                }),
                "{:?}",
                three_meta.diagnostics
            );

            // Duplicate (via brace expansion) and unreachable after catch-all
            let dup_and_subsumed = "\
---
trigger-policy-chain:
  - allow: \"**/*.ts\"
  - allow: \"**/*.{ts,tsx}\"
  - allow: \"**\"
  - allow: \"src/foo.rs\"
---
Items MUST be valid.";
            let ds_meta = lint_canon_source(
                dup_and_subsumed,
                &ParseCanonOptions::with_source_ref(".canons/items-must-be-valid.canon.md"),
            );
            let titles: Vec<&str> = ds_meta
                .diagnostics
                .iter()
                .filter_map(|d| d.title.as_deref())
                .collect();
            assert!(titles.contains(&"no-duplicate-globs"), "{titles:?}");
            assert!(titles.contains(&"no-subsumed-globs"), "{titles:?}");

            // Opposing polarity (deny carve-out before broad allow) MUST NOT trigger subsumption
            let carve_out = "\
---
trigger-policy-chain:
  - deny: \"**/test/**\"
  - allow: all
---
Items MUST be valid.";
            let carve_meta = lint_canon_source(
                carve_out,
                &ParseCanonOptions::with_source_ref(".canons/items-must-be-valid.canon.md"),
            );
            assert_eq!(carve_meta.error_count, 0, "{:?}", carve_meta.diagnostics);
            assert_eq!(carve_meta.warning_count, 0, "{:?}", carve_meta.diagnostics);
        }

        #[test]
        fn test_trigger_policy_chain_validation() {
            let opts = ParseCanonOptions::with_source_ref(".canons/items-must-be-valid.canon.md");

            // Empty `trigger-policy-chain: []` and explicit null fail
            for bad in [
                "---\ntrigger-policy-chain: []\n---\nItems MUST be valid.",
                "---\ntrigger-policy-chain:\n---\nItems MUST be valid.",
            ] {
                let m = lint_canon_source(bad, &opts);
                assert_eq!(m.result, ValidationOutcome::Fail, "{bad}");
                assert!(
                    m.diagnostics
                        .iter()
                        .any(|d| d.title.as_deref() == Some("valid-trigger-policy-chain")),
                    "{:?}",
                    m.diagnostics
                );
            }

            // Deny-only and allow-after-deny-all are untriggerable and fail
            for untriggerable in [
                "---\ntrigger-policy-chain:\n  - deny: \"**/test/**\"\n---\nItems MUST be valid.",
                "---\ntrigger-policy-chain:\n  - deny: all\n  - allow: \"**/*.rs\"\n---\nItems MUST be valid.",
            ] {
                let m = lint_canon_source(untriggerable, &opts);
                assert_eq!(m.result, ValidationOutcome::Fail, "{untriggerable}");
                assert!(
                    m.diagnostics.iter().any(|d| {
                        d.title.as_deref() == Some("valid-trigger-policy-chain")
                            && d.message.contains("no reachable 'allow'")
                    }),
                    "{:?}",
                    m.diagnostics
                );
            }
        }

        #[test]
        fn test_trigger_policy_chain_content_riders_validation() {
            let opts = ParseCanonOptions::with_source_ref(".canons/items-must-be-valid.canon.md");

            // Valid content riders, qualified catch-all before allow, and distinct riders on same glob pass cleanly.
            let valid = "\
---
trigger-policy-chain:
  - deny: all
    match-str: [\"@generated\", \"DO NOT EDIT\"]
  - allow: \"**/*.ts\"
    match-str: \"useEffect\"
  - allow: \"**/*.ts\"
    match-str: \"useLayoutEffect\"
  - allow: all
    match-regex: \"^#!/.*\\\\b(?:ba)?sh\\\\b\"
---
Items MUST be valid.";
            let m = lint_canon_source(valid, &opts);
            assert_eq!(m.result, ValidationOutcome::Pass, "{:?}", m.diagnostics);
            assert_eq!(m.warning_count, 0, "{:?}", m.diagnostics);

            // Combining match-str and match-regex fails.
            let both = "\
---
trigger-policy-chain:
  - allow: \"**/*.ts\"
    match-str: \"foo\"
    match-regex: \"bar\"
---
Items MUST be valid.";
            let m_both = lint_canon_source(both, &opts);
            assert_eq!(m_both.result, ValidationOutcome::Fail);
            assert!(
                m_both.diagnostics.iter().any(|d| {
                    d.title.as_deref() == Some("valid-trigger-policy-chain")
                        && d.message.contains("both 'match-str' and 'match-regex'")
                }),
                "{:?}",
                m_both.diagnostics
            );

            // Invalid regex emits `regex-syntax`.
            let bad_regex = "\
---
trigger-policy-chain:
  - allow: all
    match-regex: \"[unclosed\"
---
Items MUST be valid.";
            let m_re = lint_canon_source(bad_regex, &opts);
            assert_eq!(m_re.result, ValidationOutcome::Fail);
            assert!(
                m_re.diagnostics
                    .iter()
                    .any(|d| d.title.as_deref() == Some("regex-syntax")),
                "{:?}",
                m_re.diagnostics
            );

            // Identical adjacent riders on the same glob still trigger `no-duplicate-globs`.
            let dup = "\
---
trigger-policy-chain:
  - allow: \"**/*.ts\"
    match-str: \"useEffect\"
  - allow: \"**/*.ts\"
    match-str: \"useEffect\"
---
Items MUST be valid.";
            let m_dup = lint_canon_source(dup, &opts);
            assert!(
                m_dup
                    .diagnostics
                    .iter()
                    .any(|d| d.title.as_deref() == Some("no-duplicate-globs")),
                "{:?}",
                m_dup.diagnostics
            );
        }

        #[test]
        fn test_kebab_case_filenames() {
            let raw = "Items MUST be valid.";
            let bad_meta = lint_canon_source(
                raw,
                &ParseCanonOptions::with_source_ref(".canons/Bad_FileName.canon.md"),
            );
            assert!(
                bad_meta
                    .diagnostics
                    .iter()
                    .any(|d| d.title.as_deref() == Some("kebab-case-filenames")),
                "{:?}",
                bad_meta.diagnostics
            );

            let good_meta = lint_canon_source(
                raw,
                &ParseCanonOptions::with_source_ref(".canons/items-must-be-valid-1.canon.md"),
            );
            assert_eq!(good_meta.warning_count, 0, "{:?}", good_meta.diagnostics);
        }
    }

    mod body_and_anatomy_linting {
        use super::*;

        #[test]
        fn test_precedent_directive_after_invariant_passes_without_atomicity_warning() {
            let raw = "\
Boolean-returning functions MUST specify both `true` and `false` polarity in doc comments.

Precedent: Google Style Guides; Effective Java (Item 56).";

            let meta = lint_canon_source(
                raw,
                &ParseCanonOptions::with_source_ref(
                    ".canons/boolean-return-docs-must-specify-polarity.canon.md",
                ),
            );
            assert_eq!(meta.result, ValidationOutcome::Pass);
            assert_eq!(meta.error_count, 0);
            assert_eq!(meta.warning_count, 0);
        }

        #[test]
        fn test_flags_blank_and_duplicate_precedent_directives() {
            let raw = "\
Items MUST be valid.

Precedent:   

Precedent: RFC 2119.";

            let meta = lint_canon_source(
                raw,
                &ParseCanonOptions::with_source_ref(".canons/items-must-be-valid.canon.md"),
            );
            assert_eq!(meta.error_count, 0);
            assert_eq!(meta.warning_count, 2);
            assert!(
                meta.diagnostics
                    .iter()
                    .any(|d| d.title.as_deref() == Some("blank-directive"))
            );
            assert!(
                meta.diagnostics
                    .iter()
                    .any(|d| d.title.as_deref() == Some("duplicate-directive"))
            );
        }

        #[test]
        fn test_flags_lowercase_rfc2119_keywords_outside_inline_code() {
            let raw = "\
---
trigger-policy-chain:
  - allow: \"src/**/*.rs\"
---
Functions `must` obey invariants, and callers must validate inputs.";

            let meta = lint_canon_source(
                raw,
                &ParseCanonOptions::with_source_ref(".canons/callers-must-validate-inputs.md"),
            );
            assert_eq!(meta.result, ValidationOutcome::Fail);
            assert_eq!(meta.error_count, 1);
            let diag = &meta.diagnostics[0];
            assert_eq!(diag.title.as_deref(), Some("RFC 2119 Violation"));
            assert_eq!(diag.start_line, 5);
            assert_eq!(diag.start_column, Some(47));
            assert_eq!(
                diag.message,
                "Normative keyword 'must' must be uppercase 'MUST'."
            );
        }

        #[test]
        fn test_flags_blank_and_duplicate_single_occurrence_directives() {
            let raw = "\
Items MUST be valid.

Exception:   

Rationale: First reason.

Rationale: Second reason.";

            let meta = lint_canon_source(
                raw,
                &ParseCanonOptions::with_source_ref(".canons/items-must-be-valid.md"),
            );
            assert_eq!(meta.error_count, 0);
            assert_eq!(meta.warning_count, 2); // blank Exception + duplicate Rationale
        }

        #[test]
        fn test_flags_multi_paragraph_non_atomic_invariant() {
            let raw = "\
First rule paragraph MUST hold.

Second rule paragraph MUST also hold.

Rationale: Two rules in one canon.";

            let meta = lint_canon_source(
                raw,
                &ParseCanonOptions::with_source_ref(".canons/items-must-hold.md"),
            );
            assert_eq!(meta.error_count, 0);
            assert!(
                meta.diagnostics
                    .iter()
                    .any(|d| d.title.as_deref() == Some("rule-atomicity"))
            );
        }

        #[test]
        fn test_flags_directive_casing_and_deprecated_directives() {
            let raw = "\
Items MUST be valid.

exception: Legacy callers MAY bypass IFF documented.

Guidance: Use the standard helper.

## Supplement
Extra notes.

RATIONALE: Keep directives consistent.";

            let meta = lint_canon_source(
                raw,
                &ParseCanonOptions::with_source_ref(".canons/items-must-be-valid.canon.md"),
            );
            let titles: Vec<&str> = meta
                .diagnostics
                .iter()
                .filter_map(|d| d.title.as_deref())
                .collect();
            assert_eq!(
                titles
                    .iter()
                    .filter(|&&t| t == "valid-directive-casing")
                    .count(),
                2,
                "{titles:?}"
            );
            assert_eq!(
                titles
                    .iter()
                    .filter(|&&t| t == "no-deprecated-directive")
                    .count(),
                2,
                "{titles:?}"
            );
        }

        #[test]
        fn test_links_declared_in_references_flags_undeclared_and_ignores_external_or_code() {
            let raw = "\
---
references:
  - \"SPEC.md\"
---
Items MUST follow [SPEC](SPEC.md) and [architecture](docs/arch.md#overview).

See also [external](https://example.com), [anchor](#local), and `[inline](docs/ignored.md)`.

```markdown
[fenced](docs/fenced.md)
```";

            let meta = lint_canon_source(
                raw,
                &ParseCanonOptions::with_source_ref(".canons/items-must-follow-spec.canon.md"),
            );
            let link_diags: Vec<&CodeAnnotation> = meta
                .diagnostics
                .iter()
                .filter(|d| d.title.as_deref() == Some("links-declared-in-references"))
                .collect();
            assert_eq!(link_diags.len(), 1, "{link_diags:?}");
            assert!(link_diags[0].message.contains("docs/arch.md"));
        }
    }

    mod caseload_stage {
        use super::*;

        #[test]
        fn test_detects_duplicate_canon_ids_in_same_scope() {
            let ws = WorkspaceSnapshot::new()
                .with_canon_markdown(
                    "---\nid: shared-id\n---\nFirst rule MUST hold.",
                    &ParseCanonOptions::with_source_ref(".canons/a/first-must-hold.md"),
                )
                .with_canon_markdown(
                    "---\nid: shared-id\n---\nSecond rule MUST hold.",
                    &ParseCanonOptions::with_source_ref(".canons/b/second-must-hold.md"),
                );

            let caseload = Caseload::new().with_discovery(CaseloadDiscovery {
                mode: DiscoveryMode::AllCanons,
                target_files: Vec::new(),
                policy_files: Vec::new(),
                candidate_canons: vec![
                    ".canons/a/first-must-hold.md".to_string(),
                    ".canons/b/second-must-hold.md".to_string(),
                ],
                active_exhibits: ActiveExhibits::default(),
                triggers_join: BTreeMap::new(),
                ..CaseloadDiscovery::default()
            });

            let enriched =
                execute_validate(&ValidateOptions::default(), caseload, &ws).expect("validate");
            let val = enriched.validation.expect("validation present");
            assert!(val.has_errors);
            let first_meta = val.results.get(".canons/a/first-must-hold.md").unwrap();
            assert_eq!(first_meta.result, ValidationOutcome::Fail);
            assert!(
                first_meta
                    .diagnostics
                    .iter()
                    .any(|d| d.title.as_deref() == Some("duplicate-canon-id"))
            );
        }

        #[test]
        fn test_max_warnings_threshold_trips_has_errors() {
            let ws = WorkspaceSnapshot::new().with_canon_markdown(
                "---\nunknown_field: 1\n---\nRule MUST hold.",
                &ParseCanonOptions::with_source_ref(".canons/rule-must-hold.md"),
            );
            let caseload = Caseload::new().with_discovery(CaseloadDiscovery {
                mode: DiscoveryMode::AllCanons,
                target_files: Vec::new(),
                policy_files: Vec::new(),
                candidate_canons: vec![".canons/rule-must-hold.md".to_string()],
                active_exhibits: ActiveExhibits::default(),
                triggers_join: BTreeMap::new(),
                ..CaseloadDiscovery::default()
            });

            let pass_caseload = execute_validate(
                &ValidateOptions {
                    max_warnings: Some(1),
                },
                caseload.clone(),
                &ws,
            )
            .expect("validate max_warnings 1");
            assert!(!pass_caseload.validation.unwrap().has_errors);

            let fail_caseload = execute_validate(
                &ValidateOptions {
                    max_warnings: Some(0),
                },
                caseload,
                &ws,
            )
            .expect("validate max_warnings 0");
            let val = fail_caseload.validation.unwrap();
            assert!(val.has_errors);
            assert_eq!(
                val.results.get(".canons/rule-must-hold.md").unwrap().result,
                ValidationOutcome::Fail
            );
        }

        #[test]
        fn test_cross_realm_same_id_coexists_without_duplicate_canon_id_error() {
            let ws = WorkspaceSnapshot::new()
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: \"src/**/*.rs\"\n---\nLocal boolean CLI flags MUST use positive polarity.\n",
                    &ParseCanonOptions::with_source_ref(
                        ".canons/boolean-cli-flags-must-use-positive-polarity.md",
                    ),
                )
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: \"src/**/*.rs\"\n---\nBuilt-in boolean CLI flags MUST use positive polarity.\n",
                    &ParseCanonOptions::with_source_ref(
                        "standard:cli/boolean-cli-flags-must-use-positive-polarity",
                    ),
                );
            let caseload = Caseload::new().with_discovery(CaseloadDiscovery {
                mode: DiscoveryMode::AllCanons,
                target_files: Vec::new(),
                policy_files: Vec::new(),
                candidate_canons: vec![
                    ".canons/boolean-cli-flags-must-use-positive-polarity.md".to_string(),
                    "standard:cli/boolean-cli-flags-must-use-positive-polarity".to_string(),
                ],
                active_exhibits: ActiveExhibits::default(),
                triggers_join: BTreeMap::new(),
                ..CaseloadDiscovery::default()
            });

            let validated =
                execute_validate(&ValidateOptions::default(), caseload, &ws).expect("validate");
            let val = validated.validation.expect("validation");
            assert!(
                !val.has_errors,
                "cross-realm same-id canons must coexist per SPEC.md §6.2: {:?}",
                val.results
            );
            assert_eq!(val.results.len(), 2);
        }

        #[test]
        fn test_directory_hygiene_and_valid_reference_targets_in_workspace_snapshot() {
            let ws = WorkspaceSnapshot::new()
                .with_file("SPEC.md")
                .with_file("packages/ui/README.md")
                .with_file(".canons/policy-chains.yaml")
                .with_file(".canons/README.md")
                .with_file(".canons/stray-notes.txt")
                .with_file(".canons/config.yaml")
                .with_file(".canons/nested/policy-chains.yaml")
                .with_canon_markdown(
                    "---\nreferences:\n  - \"SPEC.md\"\n  - \"docs/missing.md\"\n---\nItems MUST stay grounded.",
                    &ParseCanonOptions::with_source_ref(".canons/items-must-stay-grounded.canon.md"),
                )
                .with_canon_markdown(
                    "---\nreferences:\n  - \"README.md\"\n  - \"missing-local.md\"\n---\nUI items MUST stay grounded.",
                    &ParseCanonOptions::with_source_ref(
                        "packages/ui/.canons/ui-items-must-stay-grounded.canon.md",
                    ),
                );

            let caseload = Caseload::new().with_discovery(CaseloadDiscovery {
                mode: DiscoveryMode::AllCanons,
                target_files: Vec::new(),
                policy_files: vec![".canons/policy-chains.yaml".to_string()],
                candidate_canons: vec![
                    ".canons/items-must-stay-grounded.canon.md".to_string(),
                    "packages/ui/.canons/ui-items-must-stay-grounded.canon.md".to_string(),
                ],
                active_exhibits: ActiveExhibits::default(),
                triggers_join: BTreeMap::new(),
                ..CaseloadDiscovery::default()
            });

            let validated =
                execute_validate(&ValidateOptions::default(), caseload, &ws).expect("validate");
            let val = validated.validation.expect("validation");

            // Stray non-.md file, legacy config.yaml, and nested policy-chains.yaml are flagged as workspace_file;
            // direct policy-chains.yaml is recorded as clean policy and README.md is allowed
            assert_eq!(val.canon_count(), 2);
            assert_eq!(val.policy_count(), 1);
            assert_eq!(
                val.results.get(".canons/stray-notes.txt").unwrap().kind,
                ValidationSubjectKind::WorkspaceFile
            );
            assert_eq!(
                val.results.get(".canons/config.yaml").unwrap().kind,
                ValidationSubjectKind::WorkspaceFile
            );
            assert_eq!(
                val.results
                    .get(".canons/nested/policy-chains.yaml")
                    .unwrap()
                    .kind,
                ValidationSubjectKind::WorkspaceFile
            );
            let policy_meta = val
                .results
                .get(".canons/policy-chains.yaml")
                .expect("policy file recorded");
            assert_eq!(policy_meta.kind, ValidationSubjectKind::Policy);
            assert!(policy_meta.diagnostics.is_empty());
            assert!(!val.results.contains_key(".canons/README.md"));

            let root_ref_diags: Vec<&CodeAnnotation> = val
                .results
                .get(".canons/items-must-stay-grounded.canon.md")
                .unwrap()
                .diagnostics
                .iter()
                .filter(|d| d.title.as_deref() == Some("valid-reference-targets"))
                .collect();
            assert_eq!(root_ref_diags.len(), 1, "{root_ref_diags:?}");
            assert!(root_ref_diags[0].message.contains("docs/missing.md"));

            let scoped_ref_diags: Vec<&CodeAnnotation> = val
                .results
                .get("packages/ui/.canons/ui-items-must-stay-grounded.canon.md")
                .unwrap()
                .diagnostics
                .iter()
                .filter(|d| d.title.as_deref() == Some("valid-reference-targets"))
                .collect();
            assert_eq!(scoped_ref_diags.len(), 1, "{scoped_ref_diags:?}");
            assert!(scoped_ref_diags[0].message.contains("missing-local.md"));
        }

        #[test]
        fn test_scoped_file_types_validation_aliases_occlusion_and_hygiene() {
            let ws = WorkspaceSnapshot::new()
                .with_file_type_file(
                    ".canons/file-types.yaml",
                    "file-types:\n  repo-idl:\n    - allow: \"**/*.proto\"\naliases:\n  idl: repo-idl\n",
                )
                .with_file_type_file(
                    "packages/api/.canons/file-types.yaml",
                    "file-types:\n  api-code:\n    - allow: all\n      file-type: [rust, repo-idl]\naliases:\n  acode: api-code\n",
                )
                .with_file(".canons/nested/file-types.yaml")
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: api-code\n---\nRoot canon MUST NOT see child api-code.",
                    &ParseCanonOptions::with_source_ref(".canons/root-sees-child.canon.md"),
                )
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: api-code\n  - allow: all\n    file-type: repo-idl\n---\nAPI canon MUST flag occluded repo-idl.",
                    &ParseCanonOptions::with_source_ref("packages/api/.canons/api-occluded.canon.md"),
                )
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: acode\n---\nAPI alias hint MUST suggest api-code.",
                    &ParseCanonOptions::with_source_ref("packages/api/.canons/api-alias-typo.canon.md"),
                )
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: acode\n---\nWeb canon MUST NOT see sibling alias acode.",
                    &ParseCanonOptions::with_source_ref("packages/web/.canons/web-no-sibling.canon.md"),
                );

            let caseload = Caseload::new().with_discovery(CaseloadDiscovery {
                mode: DiscoveryMode::AllCanons,
                file_type_files: vec![
                    ".canons/file-types.yaml".to_string(),
                    "packages/api/.canons/file-types.yaml".to_string(),
                ],
                candidate_canons: vec![
                    ".canons/root-sees-child.canon.md".to_string(),
                    "packages/api/.canons/api-occluded.canon.md".to_string(),
                    "packages/api/.canons/api-alias-typo.canon.md".to_string(),
                    "packages/web/.canons/web-no-sibling.canon.md".to_string(),
                ],
                ..CaseloadDiscovery::default()
            });

            let val = execute_validate(&ValidateOptions::default(), caseload, &ws)
                .expect("validate")
                .validation
                .expect("validation");

            // Direct file-types.yaml files are exempted from no-non-canon-files; nested one is flagged
            assert!(!val.results.contains_key(".canons/file-types.yaml"));
            assert!(
                !val.results
                    .contains_key("packages/api/.canons/file-types.yaml")
            );
            assert_eq!(
                val.results
                    .get(".canons/nested/file-types.yaml")
                    .expect("nested file-types.yaml flagged")
                    .kind,
                ValidationSubjectKind::WorkspaceFile
            );

            // Root cannot see child's api-code
            let root_diags = &val.results[".canons/root-sees-child.canon.md"].diagnostics;
            assert!(
                root_diags
                    .iter()
                    .any(|d| d.annotation_level == AnnotationLevel::Failure
                        && d.message.contains("api-code")),
                "{root_diags:?}"
            );

            // API canon passes schema validation and detects cross-scope subsumption occlusion
            let api_occ = &val.results["packages/api/.canons/api-occluded.canon.md"].diagnostics;
            assert!(
                !api_occ
                    .iter()
                    .any(|d| d.annotation_level == AnnotationLevel::Failure),
                "{api_occ:?}"
            );
            assert!(
                api_occ
                    .iter()
                    .any(|d| d.title.as_deref() == Some("no-subsumed-globs")),
                "{api_occ:?}"
            );

            // API canon using scoped alias `acode` gets targeted `api-code` suggestion
            let api_alias =
                &val.results["packages/api/.canons/api-alias-typo.canon.md"].diagnostics;
            assert!(
                api_alias
                    .iter()
                    .any(|d| d.message.contains("Did you mean 'api-code'")),
                "{api_alias:?}"
            );

            // Sibling web canon using `acode` fails WITHOUT seeing api's alias
            let web_alias =
                &val.results["packages/web/.canons/web-no-sibling.canon.md"].diagnostics;
            assert!(
                web_alias
                    .iter()
                    .any(|d| d.annotation_level == AnnotationLevel::Failure
                        && !d.message.contains("api-code")),
                "{web_alias:?}"
            );
        }
    }
}
