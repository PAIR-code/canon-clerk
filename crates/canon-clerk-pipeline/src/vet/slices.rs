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

//! Context-budgeted multi-slice partitioning and topological span fencing for discriminative `vet`
//! (`docs/architecture/nodes/vet.md` §4.3).

use super::decision::{max_discriminative_state_chars_for_profile, slice_fits_single_batch};
use super::exhibit_prep::PreparedFileExhibit;
use super::prompts::SliceNoulOptions;
use crate::audit::{
    RenderedFileExhibit, build_shared_case_header, format_pinned_reference_exhibits,
    is_metadata_plane_id, pack_rendered_exhibit_slices, partition_and_render_file_exhibits,
    resolve_canon_reference_paths,
};
use crate::canon::Canon;
use crate::caseload::{CaseloadDiscovery, CaseloadIntake, ExhibitAssessment};
use crate::discover::WorkspaceSnapshot;
use crate::provider::DecisionBudgetProfile;
use crate::spans::DiffHeadBudget;
use std::collections::BTreeSet;
use std::fmt::Write as _;

const SLICE_FRAME_RESERVE_CHARS: usize = 256;

/// One topologically tiled span fenced inside a discriminative `vet` slice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct VettingSpanTarget {
    pub(super) span_id: String,
    pub(super) file_path: String,
    pub(super) start_line: usize,
    pub(super) end_line: usize,
}

/// One context-budgeted discriminative `state` slice paired with the sliceable file paths and
/// localized span targets fenced inside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct VettingExhibitSlice {
    pub(super) state: String,
    pub(super) file_paths: Vec<String>,
    pub(super) spans: Vec<VettingSpanTarget>,
}

/// Execution plan for evaluating one active case within a discriminative context ceiling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum DiscriminativeCasePlan {
    /// One or more context-budgeted `state` slices whose conjunctive minimum score governs the case.
    Slices(Vec<VettingExhibitSlice>),
    /// Single exhibit or statutory reference set exceeds the discriminative window; escalate as `contested`.
    OversizedContest,
}

/// Builds a single-call or multi-slice discriminative `state` plan with adaptive topological span
/// fencing, bounded by `profile`'s single-batch `Noul` and character budgets.
#[allow(
    clippy::too_many_arguments,
    reason = "Internal slice planner assembling case overview, canon statute, references, and fenced admitted exhibits"
)]
pub(super) fn build_discriminative_case_plan(
    canon_ref: &str,
    canon: &Canon,
    admitted_exhibits: &[&ExhibitAssessment],
    intake: &CaseloadIntake,
    discovery: &CaseloadDiscovery,
    workspace: &WorkspaceSnapshot,
    profile: DecisionBudgetProfile,
    diff_head_lines: usize,
) -> DiscriminativeCasePlan {
    let max_state_chars = max_discriminative_state_chars_for_profile(profile);
    let admitted_file_paths: BTreeSet<String> = admitted_exhibits
        .iter()
        .map(|e| e.file_path.as_str())
        .filter(|id| !is_metadata_plane_id(id))
        .map(ToString::to_string)
        .collect();

    let reference_paths = resolve_canon_reference_paths(canon, workspace);
    let base_header = build_shared_case_header(
        canon_ref,
        canon,
        admitted_exhibits,
        &admitted_file_paths,
        &reference_paths,
        intake,
        discovery,
        workspace,
    );

    let all_prepared: Vec<PreparedFileExhibit> = admitted_exhibits
        .iter()
        .filter(|e| !is_metadata_plane_id(&e.file_path))
        .map(|e| PreparedFileExhibit::from_exhibit(e, intake, workspace, diff_head_lines))
        .collect();

    if all_prepared.is_empty() {
        return if base_header.len() <= max_state_chars {
            DiscriminativeCasePlan::Slices(vec![VettingExhibitSlice {
                state: base_header,
                file_paths: Vec::new(),
                spans: Vec::new(),
            }])
        } else {
            DiscriminativeCasePlan::OversizedContest
        };
    }

    let initial_noul_options = SliceNoulOptions {
        is_diff_filing: !intake.diffs.is_empty(),
        include_evidence_sufficient: true,
    };

    if let Some(single_slice) = try_single_slice_plan(
        &base_header,
        &all_prepared,
        &canon.exceptions,
        initial_noul_options,
        profile,
        max_state_chars,
    ) {
        return DiscriminativeCasePlan::Slices(vec![single_slice]);
    }

    // Multi-slice path: pin admitted reference diffs in the shared header when budget permits.
    let (shared_header, sliceable_prepared) = prepare_multi_slice_header_and_files(
        base_header,
        admitted_exhibits,
        &reference_paths,
        all_prepared,
        intake,
        workspace,
        max_state_chars,
        DiffHeadBudget(diff_head_lines),
    );

    if shared_header.len() + SLICE_FRAME_RESERVE_CHARS >= max_state_chars {
        return DiscriminativeCasePlan::OversizedContest;
    }
    let body_budget = max_state_chars - shared_header.len() - SLICE_FRAME_RESERVE_CHARS;

    let size_proxies: Vec<RenderedFileExhibit> = sliceable_prepared
        .iter()
        .enumerate()
        .map(|(idx, item)| RenderedFileExhibit {
            file_path: idx.to_string(),
            rendered: " ".repeat(item.estimated_chars),
        })
        .collect();

    let Some(groups) = pack_rendered_exhibit_slices(&size_proxies, body_budget, false) else {
        return DiscriminativeCasePlan::OversizedContest;
    };

    let total_slices = groups.len();
    let mut slices = Vec::with_capacity(total_slices);
    for (slice_idx, group) in groups.into_iter().enumerate() {
        let group_items: Vec<&PreparedFileExhibit> = group
            .into_iter()
            .filter_map(|proxy| proxy.file_path.parse::<usize>().ok())
            .filter_map(|i| sliceable_prepared.get(i))
            .collect();
        let slice = assemble_slice_refs(
            &shared_header,
            &group_items,
            &canon.exceptions,
            initial_noul_options,
            SlicePosition {
                index: slice_idx,
                total: total_slices,
            },
            profile,
            max_state_chars,
        );
        if slice.state.len() > max_state_chars {
            return DiscriminativeCasePlan::OversizedContest;
        }
        slices.push(slice);
    }

    DiscriminativeCasePlan::Slices(slices)
}

/// Assembles a single unified, full-file context-enriched re-vet slice for `target_file_paths`
/// using the unbounded post-patch diff-merge overlay (`docs/architecture/exhibits.md` §2).
///
/// Returns `None` when the unified re-vet `state` exceeds `profile`'s discriminative character ceiling.
#[allow(
    clippy::too_many_arguments,
    reason = "Internal enriched re-vet slice builder assembling shared case header and full-file post-patch exhibits"
)]
pub(super) fn build_enriched_revet_slice(
    canon_ref: &str,
    canon: &Canon,
    admitted_exhibits: &[&ExhibitAssessment],
    target_file_paths: &BTreeSet<String>,
    intake: &CaseloadIntake,
    discovery: &CaseloadDiscovery,
    workspace: &WorkspaceSnapshot,
    profile: DecisionBudgetProfile,
) -> Option<VettingExhibitSlice> {
    let max_state_chars = max_discriminative_state_chars_for_profile(profile);
    let admitted_file_paths: BTreeSet<String> = admitted_exhibits
        .iter()
        .map(|e| e.file_path.as_str())
        .filter(|id| !is_metadata_plane_id(id))
        .map(ToString::to_string)
        .collect();

    let reference_paths = resolve_canon_reference_paths(canon, workspace);
    let base_header = build_shared_case_header(
        canon_ref,
        canon,
        admitted_exhibits,
        &admitted_file_paths,
        &reference_paths,
        intake,
        discovery,
        workspace,
    );

    if base_header.len() + SLICE_FRAME_RESERVE_CHARS >= max_state_chars {
        return None;
    }
    let body_budget = max_state_chars - base_header.len() - SLICE_FRAME_RESERVE_CHARS;

    let target_prepared: Vec<PreparedFileExhibit> = admitted_exhibits
        .iter()
        .filter(|e| !is_metadata_plane_id(&e.file_path))
        .filter(|e| target_file_paths.contains(&e.file_path))
        .map(|e| PreparedFileExhibit::from_exhibit_full_file(e, intake, workspace, body_budget))
        .collect();

    if target_prepared.is_empty() {
        return None;
    }

    let refs: Vec<&PreparedFileExhibit> = target_prepared.iter().collect();
    let slice = render_slice_refs(
        &base_header,
        &refs,
        SlicePosition { index: 0, total: 1 },
        false,
    );
    (slice.state.len() <= max_state_chars).then_some(slice)
}

#[allow(
    clippy::too_many_arguments,
    reason = "Internal multi-slice header planner threading shared header, exhibits, references, workspace, budget, and diff head-context limit"
)]
fn prepare_multi_slice_header_and_files(
    mut header: String,
    admitted_exhibits: &[&ExhibitAssessment],
    reference_paths: &[String],
    all_prepared: Vec<PreparedFileExhibit>,
    intake: &CaseloadIntake,
    workspace: &WorkspaceSnapshot,
    max_state_chars: usize,
    diff_head_budget: DiffHeadBudget,
) -> (String, Vec<PreparedFileExhibit>) {
    let reference_set: BTreeSet<&str> = reference_paths.iter().map(String::as_str).collect();
    let (pinned_refs, non_ref_files) = partition_and_render_file_exhibits(
        admitted_exhibits,
        &reference_set,
        intake,
        workspace,
        diff_head_budget.lines(),
    );

    if !pinned_refs.is_empty() && !non_ref_files.is_empty() {
        let refs_slice: Vec<&RenderedFileExhibit> = pinned_refs.iter().collect();
        let pinned_section = format_pinned_reference_exhibits(&refs_slice);
        if header.len() + pinned_section.len() <= max_state_chars / 2 {
            header.push_str(&pinned_section);
            let non_ref_prepared: Vec<PreparedFileExhibit> = all_prepared
                .into_iter()
                .filter(|item| !reference_set.contains(item.file_path.as_str()))
                .collect();
            return (header, non_ref_prepared);
        }
    }

    (header, all_prepared)
}

#[derive(Debug, Clone, Copy)]
struct SlicePosition {
    index: usize,
    total: usize,
}

fn try_single_slice_plan(
    base_header: &str,
    all_prepared: &[PreparedFileExhibit],
    exceptions: &[String],
    noul_options: SliceNoulOptions,
    profile: DecisionBudgetProfile,
    max_state_chars: usize,
) -> Option<VettingExhibitSlice> {
    let total_all_spans: usize = all_prepared
        .iter()
        .map(PreparedFileExhibit::span_noul_count)
        .sum();
    let per_unit_nouls = 3 + usize::from(noul_options.is_diff_filing) + exceptions.len();
    let extra_whole = usize::from(noul_options.include_evidence_sufficient);
    let single_slice_body_est: usize =
        if per_unit_nouls * (1 + all_prepared.len()) + extra_whole + 2 * total_all_spans
            <= profile.max_nouls_per_call
        {
            all_prepared.iter().map(|p| p.estimated_chars).sum()
        } else {
            all_prepared
                .iter()
                .map(|p| p.estimated_unfenced_chars)
                .sum()
        };
    if base_header.len() + SLICE_FRAME_RESERVE_CHARS + single_slice_body_est <= max_state_chars {
        let slice = assemble_slice(
            base_header,
            all_prepared,
            exceptions,
            noul_options,
            SlicePosition { index: 0, total: 1 },
            profile,
            max_state_chars,
        );
        if slice.state.len() <= max_state_chars {
            return Some(slice);
        }
    }
    None
}

fn assemble_slice(
    shared_header: &str,
    items: &[PreparedFileExhibit],
    exceptions: &[String],
    noul_options: SliceNoulOptions,
    position: SlicePosition,
    profile: DecisionBudgetProfile,
    max_state_chars: usize,
) -> VettingExhibitSlice {
    let refs: Vec<&PreparedFileExhibit> = items.iter().collect();
    assemble_slice_refs(
        shared_header,
        &refs,
        exceptions,
        noul_options,
        position,
        profile,
        max_state_chars,
    )
}

fn assemble_slice_refs(
    shared_header: &str,
    items: &[&PreparedFileExhibit],
    exceptions: &[String],
    noul_options: SliceNoulOptions,
    position: SlicePosition,
    profile: DecisionBudgetProfile,
    max_state_chars: usize,
) -> VettingExhibitSlice {
    let span_count: usize = items.iter().map(|i| i.span_noul_count()).sum();
    let per_unit_nouls = 3 + usize::from(noul_options.is_diff_filing) + exceptions.len();
    let extra_whole = usize::from(noul_options.include_evidence_sufficient);
    if span_count > 0
        && per_unit_nouls * (1 + items.len()) + extra_whole + 2 * span_count
            <= profile.max_nouls_per_call
    {
        let fenced = render_slice_refs(shared_header, items, position, true);
        if fenced.state.len() <= max_state_chars
            && slice_fits_single_batch(&fenced, exceptions, noul_options, profile)
        {
            return fenced;
        }
    }
    render_slice_refs(shared_header, items, position, false)
}

fn render_slice_refs(
    shared_header: &str,
    items: &[&PreparedFileExhibit],
    position: SlicePosition,
    include_spans: bool,
) -> VettingExhibitSlice {
    let body_est: usize = if include_spans {
        items.iter().map(|i| i.estimated_chars).sum()
    } else {
        items.iter().map(|i| i.estimated_unfenced_chars).sum()
    };
    let mut state =
        String::with_capacity(shared_header.len() + body_est + SLICE_FRAME_RESERVE_CHARS);
    state.push_str(shared_header);
    if position.total > 1 {
        let _ = writeln!(
            state,
            "## Admitted Exhibits (Slice {} of {}, {} file exhibit(s))\n",
            position.index + 1,
            position.total,
            items.len()
        );
    } else {
        let _ = writeln!(
            state,
            "## Admitted Exhibits ({} file exhibit(s))\n",
            items.len()
        );
    }

    let mut file_paths = Vec::with_capacity(items.len());
    let mut spans = Vec::new();
    let mut next_span_num = 1usize;
    for item in items {
        let file_spans = item.render_into(&mut state, &mut next_span_num, include_spans);
        file_paths.push(item.file_path.clone());
        spans.extend(file_spans);
    }

    VettingExhibitSlice {
        state,
        file_paths,
        spans,
    }
}
