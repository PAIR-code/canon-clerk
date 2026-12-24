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

//! Grounded prompt assembly, deduplicated `references:` resolution, and constant-size (`O(1)`)
//! JSON Schema builder for `advise` (`docs/architecture/nodes/advise.md` §4).

use crate::audit::resolve_canon_reference_paths;
use crate::caseload::{
    CanonApprisalAssessment, CaseloadDiscovery, CaseloadIntake, CaseloadSurvey, InquiryKind,
    IntakeScope,
};
use crate::discover::WorkspaceSnapshot;
use serde_json::{Value, json};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

const MAX_ADVISE_REFERENCE_FILE_CHARS: usize = 12_288;
const MAX_ADVISE_TOTAL_REFERENCE_CHARS: usize = 49_152;

pub(super) const ADVISE_SYSTEM_INSTRUCTION: &str = "\
You are the Advisory Clerk for Canon Clerk issuing a prospective Advisory Opinion (`advise`).
Your primary readers are frontier AI coding agents and human contributors who ALREADY have the issue or design intent in context.
Given the prospective inquiry, repository identity context (`.survey`), applicable governing canons (including `Exception` and `Remediation` clauses), and deduplicated statutory `references:`, emit a terse, high-density, self-contained pre-flight delta brief.

Advisory Rules:
1. Zero Preamble & Strict Delta Focus:
   - NEVER restate what the issue proposes, NEVER praise the proposal, and NEVER emit a bullet merely to confirm that the proposal already complies with a canon.
   - `summary`: ONE crisp sentence (<= 25 words) stating only the bottom-line pre-flight posture (e.g., key conflict count and primary constraint area). No throat-clearing.
2. Cold-Read Self-Containment:
   - Distill each relevant canon's normative invariant, `Exception` clauses, and `Remediation` directives directly into the brief so a cold-reading agent does NOT need to open canon files.
   - Cite exact workspace-relative POSIX file paths grounded in `.survey` and `references:` whenever naming companion docs, architecture specs, manifests, or code surfaces.
3. Inquiry-Kind Adaptation:
   - `bug_report`: prioritize root-cause safety invariants, regression-test contracts, and failure-mode boundaries.
   - `change_proposal`: prioritize architectural contract alignment, doc-driven updates, CLI/schema invariants, and companion artifact requirements.
   - `question`: prioritize conceptual boundaries, architectural invariants, and authoritative documentation pointers.
   - `other`: deliver balanced pre-flight risk and invariant guidance.
4. Aggressive Pruning, Brevity & Zero Cross-Section Duplication:
   - Keep every bullet to 1-2 crisp, concrete sentences (no multi-sentence essays or generic textbook advice).
   - `risks`: concrete ways carrying out the proposal *as written* contradicts or endangers governing canons. Omit speculative or trivial risks.
   - `omissions`: concrete safeguards, companion documentation (`docs/architecture/`, `README.md`, `SPEC.md`, `llms.txt`), or CLI/test invariants overlooked by carrying out the proposal *as written*.
   - `guidance`: theme-clustered checklists ONLY for a small set of remaining non-obvious, issue-specific invariants NOT already covered in `risks` or `omissions`. NEVER repeat a canon or requirement already explained in `risks` or `omissions`. Leave `guidance` empty if `risks` and `omissions` already cover the actionable delta.
   - `suppressed_baseline_canons`: aggressively collapse universal PR/git/commit-hygiene baselines (`feat-commits`, `feat-prs`, `git-workflow/*`, generic PR-title/description rules) AND routine ambient coding/doc/test hygiene (`code-comments/*`, generic `testing/*`, generic `api-design/*` or prose style rules) UNLESS the proposal specifically puts them at risk. Keep collapsed canons out of `risks`, `omissions`, and `guidance`.
5. Strict `canon_path` Grounding:
   - Every `canon_path` cited in `risks`, `omissions`, `guidance`, and `suppressed_baseline_canons` MUST be copied verbatim from `## Applicable Governing Canons` (preserve `.canon.md` suffixes on local `.canons/` paths, e.g. `.canons/foo.canon.md`).
   - NEVER invent, guess, or cite dismissed or unlisted canon paths.";

/// Assembled `advise` user prompt alongside deterministic reference-grounding provenance.
pub(super) struct AdvisePromptBundle {
    pub user_prompt: String,
    pub grounded_references: Vec<String>,
    pub omitted_references: Vec<String>,
}

/// Assembles the grounded `advise` user prompt from `.intake`, `.discovery`, `.survey`,
/// `.screening.kind`, applicable canons, and deduplicated `<scope>/`-bounded `references:`.
pub(super) fn build_advise_prompt(
    intent: &str,
    intake: &CaseloadIntake,
    discovery: Option<&CaseloadDiscovery>,
    survey: Option<&CaseloadSurvey>,
    inquiry_kind: Option<InquiryKind>,
    applicable: &[(&String, &CanonApprisalAssessment)],
    workspace: &WorkspaceSnapshot,
) -> AdvisePromptBundle {
    let mut out = String::new();

    // 1. Prospective Inquiry & Scope
    let _ = writeln!(out, "## Prospective Inquiry\n");
    if let Some(kind) = inquiry_kind {
        let _ = writeln!(out, "- **Inquiry Kind:** `{}`", kind.as_str());
    }
    let scope_desc = describe_scope(intake, discovery);
    let _ = writeln!(out, "- **Discovery / Target Scope:** {scope_desc}\n");
    let _ = writeln!(out, "```text\n{}\n```\n", intent.trim());

    // 2. Repository Identity Context (from .survey)
    let mut survey_paths = BTreeSet::new();
    if let Some(s) = survey
        && !s.files.is_empty()
    {
        let _ = writeln!(
            out,
            "## Repository Identity Context (`.survey`, {} files)\n",
            s.files.len()
        );
        for (path, file) in &s.files {
            survey_paths.insert(path.clone());
            let trunc_note = if file.truncated { " (truncated)" } else { "" };
            let _ = writeln!(out, "### Survey File: `{path}`{trunc_note}");
            let _ = writeln!(out, "```text\n{}\n```\n", file.content.trim_end());
        }
    }

    // 3. Applicable Governing Canons
    append_applicable_canons_section(&mut out, applicable, workspace);

    // 4. Deduplicated <scope>/-bounded `references:` across applicable canons
    let (grounded_references, omitted_references) =
        append_deduplicated_references(&mut out, applicable, &survey_paths, workspace);

    AdvisePromptBundle {
        user_prompt: out,
        grounded_references,
        omitted_references,
    }
}

fn append_applicable_canons_section(
    out: &mut String,
    applicable: &[(&String, &CanonApprisalAssessment)],
    workspace: &WorkspaceSnapshot,
) {
    let _ = writeln!(
        out,
        "## Applicable Governing Canons ({})\n",
        applicable.len()
    );
    for (canon_path, assessment) in applicable {
        if let (Some(conflict), Some(omission), Some(constraint)) = (
            assessment.direct_conflict_score,
            assessment.latent_omission_score,
            assessment.design_constraint_score,
        ) {
            let _ = writeln!(
                out,
                "### Canon: `{canon_path}` (apprisal_score: {:.2}, direct_conflict: {conflict:.2}, latent_omission: {omission:.2}, design_constraint: {constraint:.2})",
                assessment.apprisal_score
            );
        } else {
            let _ = writeln!(
                out,
                "### Canon: `{canon_path}` (apprisal_score: {:.2})",
                assessment.apprisal_score
            );
        }
        if let Some(canon) = workspace.canons.get(*canon_path) {
            append_canon_details(out, canon);
        } else if !assessment.apprisal_summary.trim().is_empty() {
            let _ = writeln!(
                out,
                "- **Apprisal Notice:** {}",
                assessment.apprisal_summary.trim()
            );
        }
        out.push('\n');
    }
}

fn append_canon_details(out: &mut String, canon: &crate::canon::Canon) {
    if !canon.title.trim().is_empty() {
        let _ = writeln!(out, "- **Title:** {}", canon.title.trim());
    }
    if !canon.tags.is_empty() {
        let _ = writeln!(out, "- **Tags:** {}", canon.tags.join(", "));
    }
    if !canon.invariant.trim().is_empty() {
        let _ = writeln!(out, "- **Normative Invariant:** {}", canon.invariant.trim());
    }
    for (idx, exc) in canon.exceptions.iter().enumerate() {
        let trimmed = exc.trim();
        if !trimmed.is_empty() {
            let _ = writeln!(out, "- **Exception {}:** {trimmed}", idx + 1);
        }
    }
    for (label, value) in [
        ("Remediation", canon.remediation.as_deref()),
        ("Rationale", canon.rationale.as_deref()),
        ("Precedent", canon.precedent.as_deref()),
    ] {
        if let Some(text) = value.map(str::trim).filter(|s| !s.is_empty()) {
            let _ = writeln!(out, "- **{label}:** {text}");
        }
    }
}

fn describe_scope(intake: &CaseloadIntake, discovery: Option<&CaseloadDiscovery>) -> String {
    if !intake.target_paths.is_empty() {
        return format!("explicit targets ({})", intake.target_paths.join(", "));
    }
    if !intake.diffs.is_empty() {
        return format!("{} diff file(s)", intake.diffs.len());
    }
    if intake.scope == IntakeScope::AllTargets {
        return "all repository targets (`--all-targets`)".to_string();
    }
    if let Some(disc) = discovery {
        return format!(
            "{} ({} candidate canons)",
            disc.mode.as_str(),
            disc.candidate_canons.len()
        );
    }
    "prospective full-corpus (`all-canons`)".to_string()
}

fn append_deduplicated_references(
    out: &mut String,
    applicable: &[(&String, &CanonApprisalAssessment)],
    survey_paths: &BTreeSet<String>,
    workspace: &WorkspaceSnapshot,
) -> (Vec<String>, Vec<String>) {
    let mut ref_counts: BTreeMap<String, usize> = BTreeMap::new();
    for (canon_path, _) in applicable {
        let Some(canon) = workspace.canons.get(*canon_path) else {
            continue;
        };
        for ref_path in resolve_canon_reference_paths(canon, workspace) {
            if survey_paths.contains(&ref_path) {
                continue;
            }
            *ref_counts.entry(ref_path).or_insert(0) += 1;
        }
    }

    if ref_counts.is_empty() {
        return (Vec::new(), Vec::new());
    }

    // Prioritize references cited by the most applicable canons, tie-broken lexicographically.
    let mut ranked: Vec<(String, usize)> = ref_counts.into_iter().collect();
    ranked.sort_by(|(pa, ca), (pb, cb)| Reverse(*ca).cmp(&Reverse(*cb)).then_with(|| pa.cmp(pb)));

    let mut remaining_total = MAX_ADVISE_TOTAL_REFERENCE_CHARS;
    let mut selected: Vec<(String, String, bool)> = Vec::new();
    let mut omitted: Vec<String> = Vec::new();

    for (ref_path, _count) in ranked {
        let Some(content) = workspace
            .file_contents
            .get(&ref_path)
            .map(String::as_str)
            .filter(|s| !s.trim().is_empty())
        else {
            omitted.push(ref_path);
            continue;
        };
        if remaining_total == 0 {
            omitted.push(ref_path);
            continue;
        }
        let cap = MAX_ADVISE_REFERENCE_FILE_CHARS.min(remaining_total);
        let (bounded, truncated, used_chars) = truncate_on_char_boundary(content, cap);
        remaining_total = remaining_total.saturating_sub(used_chars);
        selected.push((ref_path, bounded, truncated));
    }

    // Emit selected references in deterministic lexicographical path order.
    selected.sort_by(|a, b| a.0.cmp(&b.0));
    omitted.sort();
    omitted.dedup();

    let mut grounded = Vec::with_capacity(selected.len());
    if !selected.is_empty() {
        let _ = writeln!(
            out,
            "## Grounded Statutory References ({} deduplicated files)\n",
            selected.len()
        );
        for (path, body, truncated) in selected {
            grounded.push(path.clone());
            let trunc_note = if truncated { " (truncated)" } else { "" };
            let _ = writeln!(out, "### Reference: `{path}`{trunc_note}");
            let _ = writeln!(out, "```text\n{}\n```\n", body.trim_end());
        }
    }

    (grounded, omitted)
}

fn truncate_on_char_boundary(input: &str, max_chars: usize) -> (String, bool, usize) {
    let mut count = 0;
    for (byte_idx, _) in input.char_indices() {
        if count == max_chars {
            return (input[..byte_idx].to_string(), true, max_chars);
        }
        count += 1;
    }
    (input.to_string(), false, count)
}

/// Builds a constant-size (`O(1)`) constrained JSON Schema for `advise`.
///
/// Exact `canon_path` membership against `.apprisal`'s `"applicable"` set is enforced
/// post-decode in [`super::decode::decode_advisory`] so large applicable canon sets never
/// exceed provider grammar-state ceilings.
pub(super) fn build_advise_schema() -> Value {
    let canon_path_item = json!({
        "type": "string",
        "description": "Exact applicable canon_path copied verbatim from `## Applicable Governing Canons` (preserve `.canon.md` suffixes on local `.canons/` paths)."
    });

    json!({
        "type": "object",
        "properties": {
            "summary": {
                "type": "string",
                "description": "One terse sentence (<= 25 words) stating only the bottom-line pre-flight posture; never restate or praise the proposal."
            },
            "risks": {
                "type": "array",
                "description": "Concrete ways carrying out the proposal as written contradicts or endangers governing canons.",
                "items": {
                    "type": "object",
                    "properties": {
                        "title": { "type": "string" },
                        "detail": { "type": "string" },
                        "canon_paths": {
                            "type": "array",
                            "items": canon_path_item
                        }
                    },
                    "propertyOrdering": ["title", "detail", "canon_paths"],
                    "required": ["title", "detail", "canon_paths"]
                }
            },
            "omissions": {
                "type": "array",
                "description": "Safeguards, companion docs, or invariants overlooked by carrying out the proposal as written.",
                "items": {
                    "type": "object",
                    "properties": {
                        "title": { "type": "string" },
                        "detail": { "type": "string" },
                        "artifact_paths": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "Exact workspace-relative POSIX paths grounded in .survey or references:."
                        },
                        "canon_paths": {
                            "type": "array",
                            "items": canon_path_item
                        }
                    },
                    "propertyOrdering": ["title", "detail", "artifact_paths", "canon_paths"],
                    "required": ["title", "detail", "artifact_paths", "canon_paths"]
                }
            },
            "guidance": {
                "type": "array",
                "description": "Self-contained, theme-clustered checklists distilling applicable canon invariants, exceptions, and remediations.",
                "items": {
                    "type": "object",
                    "properties": {
                        "theme": { "type": "string" },
                        "directives": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "guidance": { "type": "string" },
                                    "canon_paths": {
                                        "type": "array",
                                        "items": canon_path_item
                                    }
                                },
                                "propertyOrdering": ["guidance", "canon_paths"],
                                "required": ["guidance", "canon_paths"]
                            }
                        }
                    },
                    "propertyOrdering": ["theme", "directives"],
                    "required": ["theme", "directives"]
                }
            },
            "suppressed_baseline_canons": {
                "type": "array",
                "description": "Applicable universal PR/git-hygiene baseline canons intentionally collapsed unless put at risk.",
                "items": canon_path_item
            }
        },
        "propertyOrdering": [
            "summary",
            "risks",
            "omissions",
            "guidance",
            "suppressed_baseline_canons"
        ],
        "required": [
            "summary",
            "risks",
            "omissions",
            "guidance",
            "suppressed_baseline_canons"
        ]
    })
}
