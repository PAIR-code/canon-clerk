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

//! Shared-state discriminative `Noul` exhibit screening for `admit` (`google:gemini-decision-*`, `typesafe:jev-*`).

use super::exhibits::{
    ChunkPosition, RenderedExhibitChunk, non_blank, render_candidate_exhibit_chunks,
};
use super::{AdmitError, AdmitOptions, DEFAULT_ADMIT_MAX_CONCURRENT_CALLS};
use crate::canon::Canon;
use crate::caseload::{
    AdmissibilityStatus, Caseload, CaseloadDiscovery, CaseloadEvidence, CaseloadIntake,
    ExhibitAssessment, ExhibitChunkAssessment, HeuristicNode, normalize_admissibility_score,
};
use crate::concurrency::execute_bounded_stage_work;
use crate::discover::WorkspaceSnapshot;
use crate::provider::{
    DecisionBudgetProfile, DecisionRequest, DecisionResponse, ProviderError,
    StructuredModelProvider, default_concurrency_for_model,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

#[derive(Clone)]
struct PairSubject {
    composite_key: String,
    canon_ref: String,
    exhibit_id: String,
    chunk_key: String,
    chunk_index: usize,
    total_chunks: usize,
    line_range: Option<(usize, usize)>,
    question_text: String,
}

#[derive(Clone)]
struct ChunkScore {
    canon_ref: String,
    exhibit_id: String,
    chunk_index: usize,
    total_chunks: usize,
    line_range: Option<(usize, usize)>,
    score: f64,
    resolved_model: String,
}

fn append_filing_overview(
    out: &mut String,
    intake: &CaseloadIntake,
    discovery: &CaseloadDiscovery,
) {
    let _ = writeln!(out, "## Filing Overview");
    let _ = writeln!(out, "- Intake Scope: {}", intake.scope.as_str());
    let _ = writeln!(out, "- Discovery Mode: {}", discovery.mode.as_str());
    if let Some(title) = non_blank(intake.pr_title.as_deref()) {
        let _ = writeln!(out, "- PR Title: {title}");
    }
    if !intake.diffs.is_empty() {
        let _ = writeln!(
            out,
            "- Total Modified Files in Filing: {}",
            intake.diffs.len()
        );
    } else if !discovery.target_files.is_empty() {
        let _ = writeln!(
            out,
            "- Total Target Files in Scope: {}",
            discovery.target_files.len()
        );
    }
    if let Some(intent) = non_blank(intake.intent.as_deref()) {
        let _ = writeln!(out, "- Design Intent: {intent}");
    }
    out.push('\n');
}

pub(super) fn execute_admit_decisions(
    options: &AdmitOptions,
    caseload: Caseload,
    threshold: f64,
    empty_cases: BTreeMap<String, Vec<ExhibitAssessment>>,
    non_empty_cases: Vec<(String, &Canon, Vec<String>)>,
    workspace: &WorkspaceSnapshot,
    provider: &dyn StructuredModelProvider,
) -> Result<Caseload, AdmitError> {
    let intake = caseload.intake.as_ref().ok_or(AdmitError::MissingIntake)?;
    let discovery = caseload
        .discovery
        .as_ref()
        .ok_or(AdmitError::MissingDiscovery)?;
    let admit_model = caseload
        .config
        .as_ref()
        .and_then(|c| c.model_for(HeuristicNode::Admit))
        .ok_or(AdmitError::MissingConfig)?
        .to_string();

    let mut unique_exhibits = BTreeSet::new();
    for (_, _, candidate_exhibits) in &non_empty_cases {
        for exhibit_id in candidate_exhibits {
            unique_exhibits.insert(exhibit_id.clone());
        }
    }

    let mut chunks_by_exhibit: BTreeMap<String, Vec<RenderedExhibitChunk>> = BTreeMap::new();
    let mut rendered_chunks: BTreeMap<String, String> = BTreeMap::new();
    for exhibit_id in &unique_exhibits {
        let chunks =
            render_candidate_exhibit_chunks(exhibit_id, intake, workspace, options.diff_head_lines);
        for chunk in &chunks {
            rendered_chunks.insert(chunk.chunk_key.clone(), chunk.rendered.clone());
        }
        chunks_by_exhibit.insert(exhibit_id.clone(), chunks);
    }

    let mut all_pairs = Vec::new();
    for (canon_ref, canon, candidate_exhibits) in &non_empty_cases {
        for exhibit_id in candidate_exhibits {
            let Some(chunks) = chunks_by_exhibit.get(exhibit_id) else {
                continue;
            };
            for chunk in chunks {
                let composite_key = format!("{canon_ref}::{}", chunk.chunk_key);
                let question_text = build_exhibit_noul_question(canon_ref, canon, chunk);
                all_pairs.push(PairSubject {
                    composite_key,
                    canon_ref: canon_ref.clone(),
                    exhibit_id: exhibit_id.clone(),
                    chunk_key: chunk.chunk_key.clone(),
                    chunk_index: chunk.chunk_index,
                    total_chunks: chunk.total_chunks,
                    line_range: chunk.line_range,
                    question_text,
                });
            }
        }
    }
    all_pairs.sort_by(|a, b| {
        (&a.exhibit_id, a.chunk_index, &a.canon_ref).cmp(&(
            &b.exhibit_id,
            b.chunk_index,
            &b.canon_ref,
        ))
    });

    let prepared = pack_exhibit_grouped_batches(
        &all_pairs,
        &rendered_chunks,
        intake,
        discovery,
        &admit_model,
        options,
    );

    let concurrency_limit = options.max_concurrent_calls.unwrap_or_else(|| {
        default_concurrency_for_model(&admit_model, DEFAULT_ADMIT_MAX_CONCURRENT_CALLS)
    });
    let chunk_scores = run_pair_batches(&prepared, concurrency_limit, &admit_model, provider)?;
    let pair_assessments = aggregate_chunk_scores(chunk_scores, threshold);

    let mut all_exhibits: BTreeMap<String, Vec<ExhibitAssessment>> = empty_cases;
    for (canon_ref, item) in pair_assessments {
        all_exhibits.entry(canon_ref).or_default().push(item);
    }
    for items in all_exhibits.values_mut() {
        items.sort_by(|a, b| a.file_path.cmp(&b.file_path));
    }

    Ok(caseload
        .with_evidence(CaseloadEvidence::from_exhibits(all_exhibits).with_threshold(threshold)))
}

fn pack_exhibit_grouped_batches(
    sorted_pairs: &[PairSubject],
    rendered_chunks: &BTreeMap<String, String>,
    intake: &CaseloadIntake,
    discovery: &CaseloadDiscovery,
    admit_model: &str,
    options: &AdmitOptions,
) -> Vec<(Vec<PairSubject>, DecisionRequest)> {
    if sorted_pairs.is_empty() {
        return Vec::new();
    }

    let timeout_ms = options.timeout_ms;
    let budget = DecisionBudgetProfile::for_model(admit_model);
    let mut filing_overview = String::with_capacity(1024);
    append_filing_overview(&mut filing_overview, intake, discovery);
    if filing_overview.len() > budget.max_batch_chars / 4
        && let Some((idx, _)) = filing_overview
            .char_indices()
            .nth(budget.max_batch_chars / 4)
    {
        filing_overview.truncate(idx);
        filing_overview.push_str("\n... [overview truncated]\n\n");
    }

    let base_overhead = filing_overview.len() + 64;
    let mut prepared = Vec::new();
    let mut cur_pairs: Vec<PairSubject> = Vec::new();
    let mut cur_chunks: BTreeMap<(String, usize), String> = BTreeMap::new();
    let mut cur_chars = base_overhead;

    for item in sorted_pairs {
        let chunk_order_key = (item.exhibit_id.clone(), item.chunk_index);
        let ex_cost = if cur_chunks.contains_key(&chunk_order_key) {
            0
        } else {
            rendered_chunks.get(&item.chunk_key).map_or(0, String::len)
        };
        let q_cost = item.question_text.len() + 32;
        if !cur_pairs.is_empty()
            && (cur_pairs.len() >= budget.default_screening_batch_size
                || cur_chars + ex_cost + q_cost > budget.max_batch_chars)
        {
            prepared.push(finalize_admit_batch(
                cur_pairs,
                &cur_chunks,
                &filing_overview,
                rendered_chunks,
                admit_model,
                timeout_ms,
            ));
            cur_pairs = Vec::new();
            cur_chunks = BTreeMap::new();
            cur_chars = base_overhead;
        }
        if cur_chunks
            .insert(chunk_order_key, item.chunk_key.clone())
            .is_none()
        {
            cur_chars += rendered_chunks.get(&item.chunk_key).map_or(0, String::len);
        }
        cur_chars += q_cost;
        cur_pairs.push(item.clone());
    }

    if !cur_pairs.is_empty() {
        prepared.push(finalize_admit_batch(
            cur_pairs,
            &cur_chunks,
            &filing_overview,
            rendered_chunks,
            admit_model,
            timeout_ms,
        ));
    }
    prepared
}

fn finalize_admit_batch(
    batch_pairs: Vec<PairSubject>,
    batch_chunks: &BTreeMap<(String, usize), String>,
    filing_overview: &str,
    rendered_chunks: &BTreeMap<String, String>,
    admit_model: &str,
    timeout_ms: u64,
) -> (Vec<PairSubject>, DecisionRequest) {
    let mut state = String::with_capacity(filing_overview.len() + batch_chunks.len() * 512);
    state.push_str(filing_overview);
    let _ = writeln!(state, "## Candidate Exhibits ({})\n", batch_chunks.len());
    for chunk_key in batch_chunks.values() {
        if let Some(rendered) = rendered_chunks.get(chunk_key) {
            state.push_str(rendered);
        }
    }
    let mut questions = BTreeMap::new();
    for item in &batch_pairs {
        questions.insert(item.composite_key.clone(), item.question_text.clone());
    }
    (
        batch_pairs,
        DecisionRequest {
            model_specifier: admit_model.to_string(),
            state,
            questions,
            timeout_ms,
            call_label: None,
        },
    )
}

fn build_exhibit_noul_question(
    canon_ref: &str,
    canon: &Canon,
    chunk: &RenderedExhibitChunk,
) -> String {
    let exhibit_id = &chunk.exhibit_id;
    let target_label = if chunk.total_chunks > 1 {
        let qualifier = ChunkPosition {
            index: chunk.chunk_index,
            total: chunk.total_chunks,
            line_range: chunk.line_range,
        }
        .format_qualifier();
        format!("`{exhibit_id}` ({qualifier})")
    } else {
        format!("`{exhibit_id}`")
    };
    format!(
        "Governing Canon: `{canon_ref}`\n\
         Title: {}\n\
         Normative Invariant: {}\n\
         Target Candidate Exhibit: {target_label}\n\n\
         Question: Is Candidate Exhibit {target_label} admissible as direct, relevant evidence for \
         adjudicating `{canon_ref}`?\n\
         - Answer YES if {target_label}'s diff hunks or contents directly introduce, modify, or \
           evidence an instance of this canon's specific governed construct (including compliant code, \
           or exhibits evidencing a triggering feature change when a required companion update is omitted).\n\
         - Answer NO if {target_label}'s diff hunks do not touch the specific construct governed \
           by this canon (even if the file belongs to the same subsystem or directory), or if \
           `{exhibit_id}` is prose Markdown documentation (`*.md`) on a source-code canon, belongs \
           to an unrelated architectural layer, or when a commit-type precondition is unmet.",
        canon.title,
        canon.invariant.trim()
    )
}

type ChunkBatchResult = Result<Vec<ChunkScore>, AdmitError>;

fn format_admit_batch_label(batch_idx: usize, total: usize, pair_count: usize) -> String {
    if total == 1 {
        format!("{pair_count} exhibit pair(s)")
    } else {
        format!("batch {} ({pair_count} exhibit pair(s))", batch_idx + 1)
    }
}

fn run_pair_batches(
    prepared: &[(Vec<PairSubject>, DecisionRequest)],
    concurrency_limit: usize,
    model_specifier: &str,
    provider: &dyn StructuredModelProvider,
) -> ChunkBatchResult {
    let total = prepared.len();
    let batches = execute_bounded_stage_work(
        prepared,
        concurrency_limit,
        provider,
        |idx, (batch_pairs, request)| {
            let response = provider.evaluate_decisions(request)?;
            let decoded = fold_pair_batch(&response, batch_pairs, model_specifier)?;
            let label = format_admit_batch_label(idx, total, batch_pairs.len());
            Ok::<_, AdmitError>((decoded, label))
        },
    )?;

    let mut combined = Vec::new();
    for batch in batches {
        combined.extend(batch);
    }
    Ok(combined)
}

fn fold_pair_batch(
    response: &DecisionResponse,
    batch_pairs: &[PairSubject],
    model_specifier: &str,
) -> ChunkBatchResult {
    let mut out = Vec::with_capacity(batch_pairs.len());
    for item in batch_pairs {
        let raw_score = response
            .scores
            .get(&item.composite_key)
            .copied()
            .ok_or_else(|| {
                AdmitError::Provider(ProviderError::SchemaDecode {
                    model_specifier: model_specifier.to_string(),
                    message: format!(
                        "missing decision score for exhibit `{}` on case `{}`",
                        item.chunk_key, item.canon_ref
                    ),
                })
            })?;
        let score = normalize_admissibility_score(raw_score).map_err(|detail| {
            AdmitError::Provider(ProviderError::SchemaDecode {
                model_specifier: model_specifier.to_string(),
                message: format!(
                    "invalid decision score for exhibit `{}` on `{}`: {detail}",
                    item.chunk_key, item.canon_ref
                ),
            })
        })?;
        out.push(ChunkScore {
            canon_ref: item.canon_ref.clone(),
            exhibit_id: item.exhibit_id.clone(),
            chunk_index: item.chunk_index,
            total_chunks: item.total_chunks,
            line_range: item.line_range,
            score,
            resolved_model: response.resolved_model.clone(),
        });
    }
    Ok(out)
}

/// Aggregates per-chunk scores into one deterministic [`ExhibitAssessment`] per
/// `(canon_ref, exhibit_id)` via order-independent max-pooling (`max(chunk_scores)`), persisting
/// the sorted per-chunk breakdown when `total_chunks > 1`.
fn aggregate_chunk_scores(
    chunk_scores: Vec<ChunkScore>,
    threshold: f64,
) -> Vec<(String, ExhibitAssessment)> {
    let mut by_pair: BTreeMap<(String, String), Vec<ChunkScore>> = BTreeMap::new();
    for candidate in chunk_scores {
        let key = (candidate.canon_ref.clone(), candidate.exhibit_id.clone());
        by_pair.entry(key).or_default().push(candidate);
    }

    by_pair
        .into_values()
        .filter_map(|mut group| {
            group.sort_by_key(|c| c.chunk_index);
            let best = group.iter().max_by(|a, b| {
                a.score
                    .total_cmp(&b.score)
                    .then_with(|| b.chunk_index.cmp(&a.chunk_index))
            })?;
            let admissibility_status = AdmissibilityStatus::from_score(best.score, threshold);
            let admissibility_summary = if best.total_chunks > 1 {
                let qualifier = ChunkPosition {
                    index: best.chunk_index,
                    total: best.total_chunks,
                    line_range: best.line_range,
                }
                .format_qualifier();
                format!(
                    "Discriminative admissibility screen (`{}`: {:.3} -> {}; max of {} chunks, peak {qualifier}).",
                    best.resolved_model,
                    best.score,
                    admissibility_status.as_str(),
                    best.total_chunks
                )
            } else {
                format!(
                    "Discriminative admissibility screen (`{}`: {:.3} -> {}).",
                    best.resolved_model,
                    best.score,
                    admissibility_status.as_str()
                )
            };
            let chunks = if best.total_chunks > 1 {
                group
                    .iter()
                    .map(|c| ExhibitChunkAssessment {
                        chunk_index: c.chunk_index,
                        total_chunks: c.total_chunks,
                        start_line: c.line_range.map(|(s, _)| s),
                        end_line: c.line_range.map(|(_, e)| e),
                        admissibility_score: c.score,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            Some((
                best.canon_ref.clone(),
                ExhibitAssessment {
                    file_path: best.exhibit_id.clone(),
                    admissibility_summary,
                    admissibility_score: best.score,
                    admissibility_status,
                    chunks,
                },
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::admit::execute_admit;
    use crate::canon::ParseCanonOptions;
    use crate::caseload::{
        CanonDocketAssessment, CaseloadConfig, CaseloadDocket, CaseloadValidation,
        ColorabilityStatus, DEFAULT_GOOGLE_DISCRIMINATOR_MODEL,
        DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL, DiscoveryMode,
    };
    use crate::provider::{GenerationRequest, GenerationResponse, TokenUsage};

    mod shared_state_batching {
        use super::*;

        struct StubAdmitDecisions;

        impl StructuredModelProvider for StubAdmitDecisions {
            fn generate_structured(
                &self,
                _request: &GenerationRequest,
            ) -> Result<GenerationResponse, ProviderError> {
                Err(ProviderError::UnsupportedProvider {
                    provider: "typesafe".to_string(),
                    model_specifier: DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL.to_string(),
                })
            }

            fn evaluate_decisions(
                &self,
                request: &DecisionRequest,
            ) -> Result<DecisionResponse, ProviderError> {
                let mut scores = BTreeMap::new();
                for key in request.questions.keys() {
                    let score = if key.ends_with("::src/cli/app.rs") {
                        0.95
                    } else {
                        0.05
                    };
                    scores.insert(key.clone(), score);
                }
                Ok(DecisionResponse {
                    scores,
                    resolved_model: "jev-1.14.0".to_string(),
                    latency_ms: 112,
                    usage: TokenUsage::default(),
                })
            }
        }

        #[test]
        fn test_execute_admit_decisions_packs_pairs_over_shared_exhibit_state() {
            let canon_ref = ".canons/cli/rule.md";
            let ws = WorkspaceSnapshot::new()
            .with_file_content("src/cli/app.rs", "fn main() {}\n")
            .with_file_content("docs/guide.md", "# Guide\n")
            .with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - allow: \"**\"\n---\nCLI code MUST validate flags.\n",
                &ParseCanonOptions::with_source_ref(canon_ref),
            );
            let caseload = Caseload::new()
                .with_intake(CaseloadIntake {
                    target_paths: vec!["docs/guide.md".to_string(), "src/cli/app.rs".to_string()],
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery {
                    mode: DiscoveryMode::Triggered,
                    candidate_canons: vec![canon_ref.to_string()],
                    triggers_join: BTreeMap::from([(
                        canon_ref.to_string(),
                        vec!["docs/guide.md".to_string(), "src/cli/app.rs".to_string()],
                    )]),
                    ..CaseloadDiscovery::default()
                })
                .with_validation(CaseloadValidation::default())
                .with_config(
                    CaseloadConfig::default().with_node_model(
                        HeuristicNode::Admit,
                        DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL,
                    ),
                )
                .with_docket(CaseloadDocket::from_cases(BTreeMap::from([(
                    canon_ref.to_string(),
                    CanonDocketAssessment {
                        colorability_summary: "ok".to_string(),
                        colorability_score: 0.9,
                        colorability_status: ColorabilityStatus::Docketed,
                    },
                )])));

            let out = execute_admit(&AdmitOptions::default(), caseload, &ws, &StubAdmitDecisions)
                .expect("admit decision screening");
            let evidence = out.evidence.expect("evidence populated");
            assert_eq!(evidence.active_cases, vec![canon_ref.to_string()]);
            let items = &evidence.exhibits[canon_ref];
            assert_eq!(items.len(), 2);
            assert_eq!(items[0].file_path, "docs/guide.md");
            assert_eq!(items[0].admissibility_status, AdmissibilityStatus::Excluded);
            assert_eq!(items[1].file_path, "src/cli/app.rs");
            assert_eq!(items[1].admissibility_status, AdmissibilityStatus::Admitted);
        }

        #[test]
        fn test_gemini_decision_expanded_budget_packs_over_48_pairs_in_single_batch_vs_jev() {
            use std::sync::Mutex;

            struct BatchCountingDecisions {
                batch_sizes: Mutex<Vec<usize>>,
            }
            impl StructuredModelProvider for BatchCountingDecisions {
                fn generate_structured(
                    &self,
                    _request: &crate::provider::GenerationRequest,
                ) -> Result<crate::provider::GenerationResponse, ProviderError> {
                    panic!("must execute discriminative Noul path")
                }
                fn evaluate_decisions(
                    &self,
                    request: &DecisionRequest,
                ) -> Result<DecisionResponse, ProviderError> {
                    self.batch_sizes
                        .lock()
                        .unwrap()
                        .push(request.questions.len());
                    let scores = request
                        .questions
                        .keys()
                        .map(|k| (k.clone(), 0.90))
                        .collect();
                    Ok(DecisionResponse {
                        scores,
                        resolved_model: request.model_specifier.clone(),
                        latency_ms: 50,
                        usage: TokenUsage::default(),
                    })
                }
            }

            let canon_ref = ".canons/cli/rule.md";
            let mut ws = WorkspaceSnapshot::new().with_canon_markdown(
            "---\ntrigger-policy-chain:\n  - allow: \"**\"\n---\nCLI code MUST validate flags.\n",
            &ParseCanonOptions::with_source_ref(canon_ref),
        );
            let mut files = Vec::new();
            for i in 0..60 {
                let p = format!("src/cli/f_{i:02}.rs");
                ws = ws.with_file_content(&p, "fn f() {}\n");
                files.push(p);
            }

            let make_caseload = |model: &str| {
                Caseload::new()
                    .with_intake(CaseloadIntake {
                        target_paths: files.clone(),
                        ..CaseloadIntake::default()
                    })
                    .with_discovery(CaseloadDiscovery {
                        mode: DiscoveryMode::Triggered,
                        candidate_canons: vec![canon_ref.to_string()],
                        triggers_join: BTreeMap::from([(canon_ref.to_string(), files.clone())]),
                        ..CaseloadDiscovery::default()
                    })
                    .with_validation(CaseloadValidation::default())
                    .with_config(
                        CaseloadConfig::default().with_node_model(HeuristicNode::Admit, model),
                    )
                    .with_docket(CaseloadDocket::from_cases(BTreeMap::from([(
                        canon_ref.to_string(),
                        CanonDocketAssessment {
                            colorability_summary: "ok".to_string(),
                            colorability_score: 0.9,
                            colorability_status: ColorabilityStatus::Docketed,
                        },
                    )])))
            };

            let gemini_probe = BatchCountingDecisions {
                batch_sizes: Mutex::new(Vec::new()),
            };
            execute_admit(
                &AdmitOptions::default(),
                make_caseload(DEFAULT_GOOGLE_DISCRIMINATOR_MODEL),
                &ws,
                &gemini_probe,
            )
            .expect("gemini-decision-1 admit");
            assert_eq!(*gemini_probe.batch_sizes.lock().unwrap(), vec![60]);

            let jev_probe = BatchCountingDecisions {
                batch_sizes: Mutex::new(Vec::new()),
            };
            execute_admit(
                &AdmitOptions::default(),
                make_caseload(DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL),
                &ws,
                &jev_probe,
            )
            .expect("jev-latest admit");
            jev_probe.batch_sizes.lock().unwrap().sort_unstable();
            assert_eq!(*jev_probe.batch_sizes.lock().unwrap(), vec![12, 48]);
        }
    }

    mod oversized_exhibit_chunking {
        use super::*;

        #[test]
        fn test_admit_chunks_oversized_diff_and_max_pools_late_hunk() {
            use crate::caseload::{FileArtifact, FileChangeStatus};
            use std::sync::Mutex;

            struct LateHunkScoringDecisions {
                seen_keys: Mutex<Vec<String>>,
            }
            impl StructuredModelProvider for LateHunkScoringDecisions {
                fn generate_structured(
                    &self,
                    _request: &GenerationRequest,
                ) -> Result<GenerationResponse, ProviderError> {
                    panic!("must execute discriminative Noul path")
                }
                fn evaluate_decisions(
                    &self,
                    request: &DecisionRequest,
                ) -> Result<DecisionResponse, ProviderError> {
                    let mut scores = BTreeMap::new();
                    for (key, question) in &request.questions {
                        self.seen_keys.lock().unwrap().push(key.clone());
                        // Identify the chunk section in `request.state` corresponding to this question.
                        let chunk_tag = key.rsplit_once('#').map(|(_, tag)| {
                            let num = tag.strip_prefix("chunk-").unwrap_or("1");
                            format!("[chunk {num}/")
                        });
                        let chunk_has_test = match chunk_tag {
                            Some(ref marker) => request
                                .state
                                .split("### Candidate Exhibit:")
                                .find(|sec| sec.contains(marker))
                                .is_some_and(|sec| sec.contains("test_late_flaky_assertion")),
                            None => request.state.contains("test_late_flaky_assertion"),
                        };
                        let score = if chunk_has_test && question.contains("chunk") {
                            0.94
                        } else {
                            0.12
                        };
                        scores.insert(key.clone(), score);
                    }
                    Ok(DecisionResponse {
                        scores,
                        resolved_model: "gemini-decision-2".to_string(),
                        latency_ms: 42,
                        usage: TokenUsage::default(),
                    })
                }
            }

            let canon_ref = "standard:testing/order-independent";
            let file_path = "src/audit/mod.rs";
            let mut post_patch = String::new();
            for i in 1..=980 {
                if i <= 80 {
                    let _ = writeln!(post_patch, "// header line {i:03} {}", "h".repeat(42));
                } else if (120..=260).contains(&i) {
                    let _ = writeln!(
                        post_patch,
                        "fn prod_{i}() {{ let _x = \"{}\"; }}",
                        "p".repeat(45)
                    );
                } else if i == 970 {
                    let _ = writeln!(post_patch, "#[cfg(test)]");
                } else if i == 971 {
                    let _ = writeln!(post_patch, "fn test_late_flaky_assertion() {{}}");
                } else {
                    let _ = writeln!(post_patch, "// body {i}");
                }
            }
            let mut patch = String::from("@@ -120,2 +120,141 @@\n");
            for i in 120..=260 {
                let _ = writeln!(
                    patch,
                    "+fn prod_{i}() {{ let _x = \"{}\"; }}",
                    "p".repeat(45)
                );
            }
            patch.push_str(
            "@@ -969,2 +969,4 @@\n // body 969\n+#[cfg(test)]\n+fn test_late_flaky_assertion() {}\n // body 972\n",
        );

            let ws = WorkspaceSnapshot::new()
            .with_file_content(file_path, &post_patch)
            .with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - allow: \"**/*.rs\"\n---\nConcurrent test assertions MUST be order-independent.\n",
                &ParseCanonOptions::with_source_ref(canon_ref),
            );
            let caseload = Caseload::new()
                .with_intake(CaseloadIntake {
                    diffs: BTreeMap::from([(
                        file_path.to_string(),
                        FileArtifact {
                            path: file_path.to_string(),
                            status: FileChangeStatus::Modified,
                            previous_path: None,
                            lines_added: 143,
                            lines_deleted: 0,
                            patch: Some(patch),
                            patch_omission_reason: None,
                            content: None,
                            content_omission_reason: None,
                        },
                    )]),
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery {
                    mode: DiscoveryMode::Triggered,
                    candidate_canons: vec![canon_ref.to_string()],
                    triggers_join: BTreeMap::from([(
                        canon_ref.to_string(),
                        vec![file_path.to_string()],
                    )]),
                    ..CaseloadDiscovery::default()
                })
                .with_validation(CaseloadValidation::default())
                .with_config(
                    CaseloadConfig::default()
                        .with_node_model(HeuristicNode::Admit, DEFAULT_GOOGLE_DISCRIMINATOR_MODEL),
                )
                .with_docket(CaseloadDocket::from_cases(BTreeMap::from([(
                    canon_ref.to_string(),
                    CanonDocketAssessment {
                        colorability_summary: "ok".to_string(),
                        colorability_score: 0.9,
                        colorability_status: ColorabilityStatus::Docketed,
                    },
                )])));

            let probe = LateHunkScoringDecisions {
                seen_keys: Mutex::new(Vec::new()),
            };
            let out = execute_admit(&AdmitOptions::default(), caseload, &ws, &probe)
                .expect("chunked diff admit");
            let evidence = out.evidence.expect("evidence populated");
            assert_eq!(evidence.active_cases, vec![canon_ref.to_string()]);
            let items = &evidence.exhibits[canon_ref];
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].file_path, file_path);
            assert_eq!(items[0].admissibility_status, AdmissibilityStatus::Admitted);
            assert!((items[0].admissibility_score - 0.94).abs() < 1e-9);
            assert!(items[0].admissibility_summary.contains("max of "));
            assert!(
                probe.seen_keys.lock().unwrap().len() >= 2,
                "oversized diff should be screened across multiple chunks"
            );
        }

        #[test]
        fn test_admit_chunks_oversized_target_file_and_max_pools_late_section() {
            struct LateTargetScoringDecisions;
            impl StructuredModelProvider for LateTargetScoringDecisions {
                fn generate_structured(
                    &self,
                    _request: &GenerationRequest,
                ) -> Result<GenerationResponse, ProviderError> {
                    panic!("must execute discriminative Noul path")
                }
                fn evaluate_decisions(
                    &self,
                    request: &DecisionRequest,
                ) -> Result<DecisionResponse, ProviderError> {
                    let mut scores = BTreeMap::new();
                    for key in request.questions.keys() {
                        let chunk_tag = key.rsplit_once('#').map(|(_, tag)| {
                            let num = tag.strip_prefix("chunk-").unwrap_or("1");
                            format!("[chunk {num}/")
                        });
                        let has_late_test = match chunk_tag {
                            Some(ref marker) => request
                                .state
                                .split("### Candidate Exhibit:")
                                .find(|sec| sec.contains(marker))
                                .is_some_and(|sec| sec.contains("late_target_test_module")),
                            None => request.state.contains("late_target_test_module"),
                        };
                        scores.insert(key.clone(), if has_late_test { 0.88 } else { 0.10 });
                    }
                    Ok(DecisionResponse {
                        scores,
                        resolved_model: "gemini-decision-2".to_string(),
                        latency_ms: 35,
                        usage: TokenUsage::default(),
                    })
                }
            }

            let canon_ref = "standard:testing/order-independent";
            let file_path = "src/audit/mod.rs";
            let mut large_file = String::new();
            for i in 1..=320 {
                let _ = writeln!(
                    large_file,
                    "pub fn prod_fn_{i:03}() -> &'static str {{ \"{}\" }}",
                    "x".repeat(45)
                );
            }
            large_file.push_str(
            "\n#[cfg(test)]\nmod late_target_test_module {\n    #[test]\n    fn check() {}\n}\n",
        );

            let ws = WorkspaceSnapshot::new()
            .with_file_content(file_path, &large_file)
            .with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - allow: \"**/*.rs\"\n---\nConcurrent test assertions MUST be order-independent.\n",
                &ParseCanonOptions::with_source_ref(canon_ref),
            );
            let caseload = Caseload::new()
                .with_intake(CaseloadIntake {
                    target_paths: vec![file_path.to_string()],
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery {
                    mode: DiscoveryMode::Triggered,
                    candidate_canons: vec![canon_ref.to_string()],
                    triggers_join: BTreeMap::from([(
                        canon_ref.to_string(),
                        vec![file_path.to_string()],
                    )]),
                    ..CaseloadDiscovery::default()
                })
                .with_validation(CaseloadValidation::default())
                .with_config(
                    CaseloadConfig::default()
                        .with_node_model(HeuristicNode::Admit, DEFAULT_GOOGLE_DISCRIMINATOR_MODEL),
                )
                .with_docket(CaseloadDocket::from_cases(BTreeMap::from([(
                    canon_ref.to_string(),
                    CanonDocketAssessment {
                        colorability_summary: "ok".to_string(),
                        colorability_score: 0.9,
                        colorability_status: ColorabilityStatus::Docketed,
                    },
                )])));

            let out = execute_admit(
                &AdmitOptions::default(),
                caseload,
                &ws,
                &LateTargetScoringDecisions,
            )
            .expect("chunked target file admit");
            let evidence = out.evidence.expect("evidence populated");
            assert_eq!(evidence.active_cases, vec![canon_ref.to_string()]);
            let items = &evidence.exhibits[canon_ref];
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].file_path, file_path);
            assert_eq!(items[0].admissibility_status, AdmissibilityStatus::Admitted);
            assert!((items[0].admissibility_score - 0.88).abs() < 1e-9);
            assert!(items[0].admissibility_summary.contains("max of "));
            let total = items[0].chunks.len();
            assert!(total > 1);
            let expected_indices: Vec<usize> = (1..=total).collect();
            let actual_indices: Vec<usize> =
                items[0].chunks.iter().map(|c| c.chunk_index).collect();
            assert_eq!(actual_indices, expected_indices);
            assert!(items[0].chunks.iter().all(|c| c.total_chunks == total
                && c.start_line.is_some()
                && c.end_line.is_some()));
            assert!((items[0].chunks[total - 1].admissibility_score - 0.88).abs() < 1e-9);
            assert!(
                items[0]
                    .chunks
                    .iter()
                    .take(total - 1)
                    .all(|c| (c.admissibility_score - 0.10).abs() < 1e-9)
            );
        }

        #[test]
        fn test_admit_single_chunk_target_file_omits_persisted_chunks() {
            struct SingleChunkDecisions;
            impl StructuredModelProvider for SingleChunkDecisions {
                fn generate_structured(
                    &self,
                    _request: &GenerationRequest,
                ) -> Result<GenerationResponse, ProviderError> {
                    panic!("must execute discriminative Noul path")
                }
                fn evaluate_decisions(
                    &self,
                    request: &DecisionRequest,
                ) -> Result<DecisionResponse, ProviderError> {
                    let scores = request
                        .questions
                        .keys()
                        .map(|k| (k.clone(), 0.75))
                        .collect();
                    Ok(DecisionResponse {
                        scores,
                        resolved_model: "gemini-decision-2".to_string(),
                        latency_ms: 15,
                        usage: TokenUsage::default(),
                    })
                }
            }

            let canon_ref = "standard:testing/order-independent";
            let file_path = "src/small.rs";
            let ws = WorkspaceSnapshot::new()
                .with_file_content(file_path, "pub fn ok() -> usize { 1 }\n")
                .with_canon_markdown(
                    "---\ntrigger-policy-chain:\n  - allow: \"**/*.rs\"\n---\nConcurrent test assertions MUST be order-independent.\n",
                    &ParseCanonOptions::with_source_ref(canon_ref),
                );
            let caseload = Caseload::new()
                .with_intake(CaseloadIntake {
                    target_paths: vec![file_path.to_string()],
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery {
                    mode: DiscoveryMode::Triggered,
                    candidate_canons: vec![canon_ref.to_string()],
                    triggers_join: BTreeMap::from([(
                        canon_ref.to_string(),
                        vec![file_path.to_string()],
                    )]),
                    ..CaseloadDiscovery::default()
                })
                .with_validation(CaseloadValidation::default())
                .with_config(
                    CaseloadConfig::default()
                        .with_node_model(HeuristicNode::Admit, DEFAULT_GOOGLE_DISCRIMINATOR_MODEL),
                )
                .with_docket(CaseloadDocket::from_cases(BTreeMap::from([(
                    canon_ref.to_string(),
                    CanonDocketAssessment {
                        colorability_summary: "ok".to_string(),
                        colorability_score: 0.9,
                        colorability_status: ColorabilityStatus::Docketed,
                    },
                )])));

            let out = execute_admit(
                &AdmitOptions::default(),
                caseload,
                &ws,
                &SingleChunkDecisions,
            )
            .expect("single-chunk target file admit");
            let items = &out.evidence.expect("evidence populated").exhibits[canon_ref];
            assert_eq!(items.len(), 1);
            assert!(items[0].chunks.is_empty());
        }
    }
}
