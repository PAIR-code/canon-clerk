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

use super::exhibits::{append_candidate_exhibit_section, non_blank};
use super::{AdmitError, AdmitOptions, DEFAULT_ADMIT_MAX_CONCURRENT_CALLS};
use crate::canon::Canon;
use crate::caseload::{
    AdmissibilityStatus, Caseload, CaseloadDiscovery, CaseloadEvidence, CaseloadIntake,
    ExhibitAssessment, HeuristicNode, normalize_admissibility_score,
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
    question_text: String,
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
    let mut all_pairs = Vec::new();
    for (canon_ref, canon, candidate_exhibits) in &non_empty_cases {
        for exhibit_id in candidate_exhibits {
            unique_exhibits.insert(exhibit_id.clone());
            let composite_key = format!("{canon_ref}::{exhibit_id}");
            let question_text = build_exhibit_noul_question(canon_ref, canon, exhibit_id);
            all_pairs.push(PairSubject {
                composite_key,
                canon_ref: canon_ref.clone(),
                exhibit_id: exhibit_id.clone(),
                question_text,
            });
        }
    }
    all_pairs.sort_by(|a, b| (&a.exhibit_id, &a.canon_ref).cmp(&(&b.exhibit_id, &b.canon_ref)));

    let prepared = pack_exhibit_grouped_batches(
        &all_pairs,
        &unique_exhibits,
        intake,
        discovery,
        workspace,
        &admit_model,
        options,
    );

    let concurrency_limit = options.max_concurrent_calls.unwrap_or_else(|| {
        default_concurrency_for_model(&admit_model, DEFAULT_ADMIT_MAX_CONCURRENT_CALLS)
    });
    let pair_assessments = run_pair_batches(
        &prepared,
        concurrency_limit,
        threshold,
        &admit_model,
        provider,
    )?;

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
    unique_exhibits: &BTreeSet<String>,
    intake: &CaseloadIntake,
    discovery: &CaseloadDiscovery,
    workspace: &WorkspaceSnapshot,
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

    let mut rendered_exhibits = BTreeMap::new();
    for exhibit_id in unique_exhibits {
        let mut buf = String::with_capacity(512);
        append_candidate_exhibit_section(
            &mut buf,
            exhibit_id,
            intake,
            workspace,
            options.diff_head_lines,
        );
        rendered_exhibits.insert(exhibit_id.clone(), buf);
    }

    let base_overhead = filing_overview.len() + 64;
    let mut prepared = Vec::new();
    let mut cur_pairs: Vec<PairSubject> = Vec::new();
    let mut cur_exhibits: BTreeSet<String> = BTreeSet::new();
    let mut cur_chars = base_overhead;

    for item in sorted_pairs {
        let ex_cost = if cur_exhibits.contains(&item.exhibit_id) {
            0
        } else {
            rendered_exhibits
                .get(&item.exhibit_id)
                .map_or(0, String::len)
        };
        let q_cost = item.question_text.len() + 32;
        if !cur_pairs.is_empty()
            && (cur_pairs.len() >= budget.default_screening_batch_size
                || cur_chars + ex_cost + q_cost > budget.max_batch_chars)
        {
            prepared.push(finalize_admit_batch(
                cur_pairs,
                &cur_exhibits,
                &filing_overview,
                &rendered_exhibits,
                admit_model,
                timeout_ms,
            ));
            cur_pairs = Vec::new();
            cur_exhibits = BTreeSet::new();
            cur_chars = base_overhead;
        }
        if cur_exhibits.insert(item.exhibit_id.clone()) {
            cur_chars += rendered_exhibits
                .get(&item.exhibit_id)
                .map_or(0, String::len);
        }
        cur_chars += q_cost;
        cur_pairs.push(item.clone());
    }

    if !cur_pairs.is_empty() {
        prepared.push(finalize_admit_batch(
            cur_pairs,
            &cur_exhibits,
            &filing_overview,
            &rendered_exhibits,
            admit_model,
            timeout_ms,
        ));
    }
    prepared
}

fn finalize_admit_batch(
    batch_pairs: Vec<PairSubject>,
    batch_exhibits: &BTreeSet<String>,
    filing_overview: &str,
    rendered_exhibits: &BTreeMap<String, String>,
    admit_model: &str,
    timeout_ms: u64,
) -> (Vec<PairSubject>, DecisionRequest) {
    let mut state = String::with_capacity(filing_overview.len() + batch_exhibits.len() * 512);
    state.push_str(filing_overview);
    let _ = writeln!(state, "## Candidate Exhibits ({})\n", batch_exhibits.len());
    for exhibit_id in batch_exhibits {
        if let Some(rendered) = rendered_exhibits.get(exhibit_id) {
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

fn build_exhibit_noul_question(canon_ref: &str, canon: &Canon, exhibit_id: &str) -> String {
    format!(
        "Governing Canon: `{canon_ref}`\n\
         Title: {}\n\
         Normative Invariant: {}\n\
         Target Candidate Exhibit: `{exhibit_id}`\n\n\
         Question: Is Candidate Exhibit `{exhibit_id}` admissible as direct, relevant evidence for \
         adjudicating `{canon_ref}`?\n\
         - Answer YES if `{exhibit_id}`'s diff hunks or contents directly introduce, modify, or \
           evidence an instance of this canon's specific governed construct (including compliant code, \
           or exhibits evidencing a triggering feature change when a required companion update is omitted).\n\
         - Answer NO if `{exhibit_id}`'s diff hunks do not touch the specific construct governed \
           by this canon (even if the file belongs to the same subsystem or directory), or if \
           `{exhibit_id}` is prose Markdown documentation (`*.md`) on a source-code canon, belongs \
           to an unrelated architectural layer, or when a commit-type precondition is unmet.",
        canon.title,
        canon.invariant.trim()
    )
}

type PairBatchResult = Result<Vec<(String, ExhibitAssessment)>, AdmitError>;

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
    threshold: f64,
    model_specifier: &str,
    provider: &dyn StructuredModelProvider,
) -> PairBatchResult {
    let total = prepared.len();
    let batches = execute_bounded_stage_work(
        prepared,
        concurrency_limit,
        provider,
        |idx, (batch_pairs, request)| {
            let response = provider.evaluate_decisions(request)?;
            let decoded = fold_pair_batch(&response, batch_pairs, threshold, model_specifier)?;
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
    threshold: f64,
    model_specifier: &str,
) -> PairBatchResult {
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
                        item.exhibit_id, item.canon_ref
                    ),
                })
            })?;
        let admissibility_score = normalize_admissibility_score(raw_score).map_err(|detail| {
            AdmitError::Provider(ProviderError::SchemaDecode {
                model_specifier: model_specifier.to_string(),
                message: format!(
                    "invalid decision score for exhibit `{}` on `{}`: {detail}",
                    item.exhibit_id, item.canon_ref
                ),
            })
        })?;
        let admissibility_status = AdmissibilityStatus::from_score(admissibility_score, threshold);
        let admissibility_summary = format!(
            "Discriminative admissibility screen (`{}`: {:.3} -> {}).",
            response.resolved_model,
            admissibility_score,
            admissibility_status.as_str()
        );
        out.push((
            item.canon_ref.clone(),
            ExhibitAssessment {
                file_path: item.exhibit_id.clone(),
                admissibility_summary,
                admissibility_score,
                admissibility_status,
            },
        ));
    }
    Ok(out)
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
                CaseloadConfig::default()
                    .with_node_model(HeuristicNode::Admit, DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL),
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
                .with_config(CaseloadConfig::default().with_node_model(HeuristicNode::Admit, model))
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
