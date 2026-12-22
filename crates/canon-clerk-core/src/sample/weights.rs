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

//! Module-private multi-strategy weighting (equal-splits, uniform, size-weighted, blended)
//! and Efraimidis–Spirakis key ranking.

use crate::caseload::{CensusEntry, SampleStrategy};
use ring::digest::{Context, SHA256};
use std::collections::BTreeMap;

/// Eligible candidate paired with its normalized weight and Efraimidis–Spirakis priority key.
pub(super) struct RankedCandidate<'a> {
    pub(super) entry: &'a CensusEntry,
    pub(super) weight: f64,
    pub(super) key: f64,
}

#[derive(Default)]
struct DirNode {
    subdirs: BTreeMap<String, DirNode>,
    files: Vec<usize>,
}

/// Computes normalized candidate weights according to `strategy` and ranks eligible candidates in
/// descending Efraimidis–Spirakis key order with lexicographical `path` tie-breaking.
pub(super) fn rank_candidates<'a>(
    eligible: &[&'a CensusEntry],
    seed: &str,
    strategy: SampleStrategy,
    max_file_chars_limit: usize,
) -> Vec<RankedCandidate<'a>> {
    if eligible.is_empty() {
        return Vec::new();
    }

    let weights = compute_weights(eligible, strategy, max_file_chars_limit);

    let mut ranked: Vec<RankedCandidate<'a>> = eligible
        .iter()
        .enumerate()
        .map(|(idx, entry)| {
            let weight = weights[idx];
            let key = efraimidis_spirakis_key(KeyInput {
                seed,
                path: &entry.path,
                weight,
            });
            RankedCandidate { entry, weight, key }
        })
        .collect();

    ranked.sort_by(|a, b| {
        b.key
            .total_cmp(&a.key)
            .then_with(|| a.entry.path.cmp(&b.entry.path))
    });
    ranked
}

fn compute_weights(
    eligible: &[&CensusEntry],
    strategy: SampleStrategy,
    max_file_chars_limit: usize,
) -> Vec<f64> {
    match strategy {
        SampleStrategy::EqualSplits => equal_splits_weights(eligible),
        SampleStrategy::Uniform => uniform_weights(eligible.len()),
        SampleStrategy::SizeWeighted => size_weighted_weights(eligible, max_file_chars_limit),
        SampleStrategy::Blended => {
            let equal_splits = equal_splits_weights(eligible);
            let uniform = uniform_weights(eligible.len());
            let size_weighted = size_weighted_weights(eligible, max_file_chars_limit);
            equal_splits
                .into_iter()
                .zip(uniform)
                .zip(size_weighted)
                .map(|((e, u), s)| (e + u + s) / 3.0)
                .collect()
        }
    }
}

fn equal_splits_weights(eligible: &[&CensusEntry]) -> Vec<f64> {
    let mut root = DirNode::default();
    for (idx, entry) in eligible.iter().enumerate() {
        insert_path(&mut root, &entry.path, idx);
    }
    let mut weights = vec![0.0_f64; eligible.len()];
    assign_equal_splits(&root, 1.0, &mut weights);
    weights
}

fn uniform_weights(count: usize) -> Vec<f64> {
    vec![1.0 / (count as f64); count]
}

fn size_weighted_weights(eligible: &[&CensusEntry], max_file_chars_limit: usize) -> Vec<f64> {
    let byte_cap = (max_file_chars_limit as u64).saturating_mul(4).max(1);
    let capped: Vec<f64> = eligible
        .iter()
        .map(|entry| entry.bytes.clamp(1, byte_cap) as f64)
        .collect();
    let total: f64 = capped.iter().sum();
    capped.into_iter().map(|b| b / total).collect()
}

fn insert_path(root: &mut DirNode, path: &str, candidate_idx: usize) {
    let mut parts = path.split('/').peekable();
    let mut current = root;
    while let Some(segment) = parts.next() {
        if parts.peek().is_none() {
            current.files.push(candidate_idx);
        } else {
            current = current.subdirs.entry(segment.to_string()).or_default();
        }
    }
}

fn assign_equal_splits(node: &DirNode, weight: f64, weights: &mut [f64]) {
    let branches = node.subdirs.len() + usize::from(!node.files.is_empty());
    if branches == 0 {
        return;
    }

    let branch_weight = weight / (branches as f64);

    if !node.files.is_empty() {
        let file_weight = branch_weight / (node.files.len() as f64);
        for &idx in &node.files {
            weights[idx] = file_weight;
        }
    }

    for child in node.subdirs.values() {
        assign_equal_splits(child, branch_weight, weights);
    }
}

struct KeyInput<'a> {
    seed: &'a str,
    path: &'a str,
    weight: f64,
}

/// Computes `ln(u_f) / w_f` using FIPS 180-4 SHA-256 and pure-Rust `libm::log` for
/// bit-for-bit cross-platform reproducibility.
fn efraimidis_spirakis_key(input: KeyInput<'_>) -> f64 {
    let mut ctx = Context::new(&SHA256);
    ctx.update(input.seed.as_bytes());
    ctx.update(&[0u8]);
    ctx.update(input.path.as_bytes());
    let digest = ctx.finish();

    let mut head = [0u8; 8];
    head.copy_from_slice(&digest.as_ref()[..8]);
    let mantissa = u64::from_be_bytes(head) >> 11;
    // Map strictly into (0, 1) to avoid ln(0) or ln(1) = 0 singularities.
    let uniform = ((mantissa as f64) + 0.5) / ((1_u64 << 53) as f64);
    libm::log(uniform) / input.weight
}
