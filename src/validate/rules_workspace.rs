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

//! Workspace-level directory hygiene and reference-target lint rules (`docs/architecture/nodes/validate.md`).

use crate::canon::{
    Canon, CanonScope, CanonSourceKind, ExtractedFrontmatter, SourceSpan, has_directory_traversal,
};
use crate::caseload::{
    AnnotationLevel, CaseloadDiscovery, CodeAnnotation, DiscoveryMode, ValidationSubjectKind,
};
use crate::discover::{GlobPattern, WorkspaceSnapshot, scope_relative_path};
use std::collections::BTreeMap;

pub(crate) fn extract_reference_patterns(extracted: Option<&ExtractedFrontmatter>) -> Vec<String> {
    let Some(ext) = extracted else {
        return Vec::new();
    };
    let Some(val) = ext.frontmatter.get("references") else {
        return Vec::new();
    };
    match val {
        serde_yaml::Value::String(s) => vec![s.clone()],
        serde_yaml::Value::Sequence(seq) => seq
            .iter()
            .filter_map(|v| v.as_str().map(ToOwned::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

pub(crate) fn check_valid_reference_targets(
    canon_ref: &str,
    canon: &Canon,
    workspace: &WorkspaceSnapshot,
    out: &mut Vec<CodeAnnotation>,
) {
    if canon.source_kind != Some(CanonSourceKind::Workspace) {
        return;
    }

    let scope_obj = canon.scope.as_deref().map(|s| CanonScope(s.to_string()));
    for entry in &canon.frontmatter_key_spans {
        if entry.key != "references" {
            continue;
        }
        let items: Vec<(String, SourceSpan)> = match &entry.raw_value {
            serde_yaml::Value::String(s) => vec![(s.clone(), entry.value_span)],
            serde_yaml::Value::Sequence(seq) => seq
                .iter()
                .enumerate()
                .filter_map(|(idx, v)| {
                    let s = v.as_str()?.to_string();
                    let span = entry
                        .item_spans
                        .get(idx)
                        .copied()
                        .unwrap_or(entry.value_span);
                    Some((s, span))
                })
                .collect(),
            _ => Vec::new(),
        };

        for (pattern, span) in items {
            if canon.scope.is_some() && has_directory_traversal(&pattern) {
                continue;
            }
            let Ok(glob) = GlobPattern::parse(&pattern) else {
                continue;
            };
            let matched = workspace.existing_files.iter().any(|existing| {
                scope_relative_path(existing, scope_obj.as_ref())
                    .is_some_and(|rel| glob.is_match(&rel))
            });
            if !matched {
                out.push(CodeAnnotation {
                    path: canon_ref.to_string(),
                    start_line: span.start_line,
                    end_line: span.end_line,
                    start_column: Some(span.start_column),
                    end_column: Some(span.end_column),
                    annotation_level: AnnotationLevel::Warning,
                    message: format!(
                        "Reference pattern '{pattern}' matches zero files in the workspace (SPEC.md §4.2.7)."
                    ),
                    title: Some("valid-reference-targets".to_string()),
                });
            }
        }
    }
}

pub(crate) fn check_no_non_canon_files(
    discovery: &CaseloadDiscovery,
    workspace: &WorkspaceSnapshot,
    raw_results: &mut BTreeMap<String, (ValidationSubjectKind, Vec<CodeAnnotation>)>,
    total_warnings: &mut usize,
) {
    for rel_path in &workspace.existing_files {
        let in_canons_dir = rel_path.starts_with(".canons/") || rel_path.contains("/.canons/");
        if !in_canons_dir {
            continue;
        }
        if rel_path.to_ascii_lowercase().ends_with(".md") {
            continue;
        }
        if crate::policy::is_direct_policy_file_path(rel_path)
            || crate::policy::is_direct_file_types_file_path(rel_path)
            || crate::policy::is_direct_semantic_classes_file_path(rel_path)
        {
            continue;
        }
        let should_report = discovery.mode == DiscoveryMode::AllCanons
            || discovery.target_files.iter().any(|t| t == rel_path);
        if !should_report {
            continue;
        }

        let diag = CodeAnnotation {
            path: rel_path.clone(),
            start_line: 1,
            end_line: 1,
            start_column: Some(1),
            end_column: Some(1),
            annotation_level: AnnotationLevel::Warning,
            message: format!(
                "Non-canon file '{rel_path}' resides under '.canons/'. Remove it or move it outside '.canons/' (only '.md' files and direct '.canons/policy-chains.yaml', '.canons/file-types.yaml', or '.canons/semantic-classes.yaml' files are permitted)."
            ),
            title: Some("no-non-canon-files".to_string()),
        };
        *total_warnings += 1;
        raw_results
            .entry(rel_path.clone())
            .or_insert_with(|| (ValidationSubjectKind::WorkspaceFile, Vec::new()))
            .1
            .push(diag);
    }
}
