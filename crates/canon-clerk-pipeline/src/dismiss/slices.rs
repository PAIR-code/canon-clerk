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

//! Unfenced context-budgeted multi-slice partitioning for discriminative `dismiss`.

use crate::audit::{
    RenderedFileExhibit, build_shared_case_header, is_metadata_plane_id,
    pack_rendered_exhibit_slices, resolve_canon_reference_paths,
};
use crate::canon::Canon;
use crate::caseload::{CaseloadDiscovery, CaseloadIntake, ExhibitAssessment};
use crate::discover::WorkspaceSnapshot;
use crate::provider::DecisionBudgetProfile;
use crate::spans::DiffHeadBudget;
use crate::vet::decision::max_discriminative_state_chars_for_profile;
use crate::vet::exhibit_prep::PreparedFileExhibit;
use crate::vet::slices::{
    DiscriminativeCasePlan, SLICE_FRAME_RESERVE_CHARS, SlicePosition, VettingExhibitSlice,
    prepare_multi_slice_header_and_files, render_slice_refs,
};
use std::collections::BTreeSet;

/// Builds an unfenced single-call or multi-slice discriminative `state` plan bounded by `profile`'s
/// character budget (used by `dismiss` where span fencing is unnecessary).
#[allow(
    clippy::too_many_arguments,
    reason = "Internal slice planner assembling case overview, canon statute, references, and unfenced admitted exhibits"
)]
pub(crate) fn build_unfenced_case_plan(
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

    let single_body_est: usize = all_prepared
        .iter()
        .map(|p| p.estimated_unfenced_chars)
        .sum();
    if base_header.len() + SLICE_FRAME_RESERVE_CHARS + single_body_est <= max_state_chars {
        let refs: Vec<&PreparedFileExhibit> = all_prepared.iter().collect();
        let slice = render_slice_refs(
            &base_header,
            &refs,
            SlicePosition { index: 0, total: 1 },
            false,
        );
        if slice.state.len() <= max_state_chars {
            return DiscriminativeCasePlan::Slices(vec![slice]);
        }
    }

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
            rendered: " ".repeat(item.estimated_unfenced_chars),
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
        let slice = render_slice_refs(
            &shared_header,
            &group_items,
            SlicePosition {
                index: slice_idx,
                total: total_slices,
            },
            false,
        );
        if slice.state.len() > max_state_chars {
            return DiscriminativeCasePlan::OversizedContest;
        }
        slices.push(slice);
    }
    DiscriminativeCasePlan::Slices(slices)
}
