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

//! Terminal 7-stage Funnel Provenance receipt and `stylish`/`compact`/`json` output formatters for `canon-clerk vet`.

use super::{VetArgs, VetFormat};
use crate::caseload::{
    Caseload, CaseloadDiscovery, CaseloadDocket, CaseloadEvidence, CaseloadVetting, HeuristicNode,
    VettingStatus,
};
use crate::cli::CliError;
use crate::cli::args::SortOrder;
use crate::cli::provenance::{
    StageDisposition, write_admit_provenance, write_closure_configure_provenance,
    write_discover_provenance, write_docket_provenance, write_filing_intake_provenance,
    write_validate_provenance, write_vet_provenance,
};
use crate::cli::telemetry::resolve_verbose_flag;
use std::collections::BTreeMap;
use std::io::Write;

/// Complete provenance watermarks across the 7-stage `[intake, discover, validate, configure, docket, admit, vet]` closure.
#[derive(Debug, Clone, Copy)]
pub(super) struct VetWatermarks {
    pub intake: StageDisposition,
    pub discover: StageDisposition,
    pub validate: StageDisposition,
    pub configure: StageDisposition,
    pub docket: StageDisposition,
    pub admit: StageDisposition,
    pub vet: StageDisposition,
    pub total_workspace_canons: Option<usize>,
    pub docket_threshold: f64,
    pub admit_threshold: f64,
    pub vet_threshold: f64,
}

impl VetWatermarks {
    pub(super) const fn pre_populated(
        docket_threshold: f64,
        admit_threshold: f64,
        vet_threshold: f64,
    ) -> Self {
        Self {
            intake: StageDisposition::PrePopulated,
            discover: StageDisposition::PrePopulated,
            validate: StageDisposition::PrePopulated,
            configure: StageDisposition::PrePopulated,
            docket: StageDisposition::PrePopulated,
            admit: StageDisposition::PrePopulated,
            vet: StageDisposition::PrePopulated,
            total_workspace_canons: None,
            docket_threshold,
            admit_threshold,
            vet_threshold,
        }
    }
}

pub(super) fn render_vet_output(
    args: &VetArgs,
    caseload: &Caseload,
    watermarks: &VetWatermarks,
    env: &BTreeMap<String, String>,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let verbose = resolve_verbose_flag(args.verbose, env)?;
    let effective_format = if args.io.json {
        VetFormat::Json
    } else {
        args.format
    };

    match effective_format {
        VetFormat::Json => {
            let serialized = serde_json::to_string_pretty(caseload).map_err(|err| {
                CliError::runtime(format!("Failed to serialize Caseload JSON: {err}"))
            })?;
            writeln!(stdout, "{serialized}")
                .map_err(|err| CliError::runtime(format!("Failed to write to stdout: {err}")))?;
        }
        VetFormat::Compact => {
            if let Some(vetting) = &caseload.vetting {
                render_compact_output(vetting, args.sort, stdout).map_err(|err| {
                    CliError::runtime(format!("Failed to write compact output: {err}"))
                })?;
            }
        }
        VetFormat::Stylish => {
            render_stylish_output(caseload, watermarks, verbose, args.sort, stdout).map_err(
                |err| CliError::runtime(format!("Failed to write stylish output: {err}")),
            )?;
        }
    }

    Ok(())
}

fn render_compact_output(
    vetting: &CaseloadVetting,
    sort: SortOrder,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    let mut entries: Vec<_> = vetting
        .cases
        .iter()
        .filter(|(_, assessment)| assessment.vetting_status != VettingStatus::Vetted)
        .collect();
    if sort != SortOrder::Canon {
        entries.sort_by(|(a_ref, a), (b_ref, b)| {
            sort.cmp_by_score(
                a.vetting_score,
                a_ref.as_str(),
                b.vetting_score,
                b_ref.as_str(),
            )
        });
    }
    for (canon_ref, assessment) in entries {
        let single_line = assessment
            .vetting_summary
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let spans_col = if assessment.contested_spans.is_empty() {
            "-".to_string()
        } else {
            assessment
                .contested_spans
                .iter()
                .map(|s| format!("{}:L{}..L{}", s.path, s.start_line, s.end_line))
                .collect::<Vec<_>>()
                .join(",")
        };
        writeln!(
            stdout,
            "{canon_ref}\t{}\t{:.2}\t{single_line}\t{spans_col}",
            assessment.vetting_status.as_str(),
            assessment.vetting_score
        )?;
    }
    Ok(())
}

fn render_stylish_output(
    caseload: &Caseload,
    wm: &VetWatermarks,
    verbose: bool,
    sort: SortOrder,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    writeln!(stdout, "Pipeline Provenance:")?;
    write_filing_intake_provenance(caseload.intake.as_ref(), wm.intake, stdout)?;
    write_discover_provenance(
        caseload.discovery.as_ref(),
        wm.discover,
        wm.total_workspace_canons,
        stdout,
    )?;
    write_validate_provenance(caseload.validation.as_ref(), wm.validate, stdout)?;
    write_closure_configure_provenance(
        caseload,
        &[
            HeuristicNode::Docket,
            HeuristicNode::Admit,
            HeuristicNode::Vet,
        ],
        wm.configure,
        stdout,
    )?;
    write_docket_provenance(
        caseload.docket.as_ref(),
        wm.docket,
        wm.docket_threshold,
        stdout,
    )?;
    write_admit_provenance(
        caseload.evidence.as_ref(),
        wm.admit,
        wm.admit_threshold,
        stdout,
    )?;
    write_vet_provenance(
        caseload.vetting.as_ref(),
        caseload.evidence.as_ref(),
        wm.vet,
        wm.vet_threshold,
        stdout,
    )?;
    writeln!(stdout)?;

    if let Some(vetting) = &caseload.vetting {
        let display = VettingDisplayOptions {
            threshold: wm.vet_threshold,
            verbose,
            sort,
        };
        write_vetting_summary(
            vetting,
            caseload.discovery.as_ref(),
            caseload.docket.as_ref(),
            caseload.evidence.as_ref(),
            display,
            stdout,
        )?;
    }

    Ok(())
}

#[derive(Debug, Clone, Copy)]
struct VettingDisplayOptions {
    threshold: f64,
    verbose: bool,
    sort: SortOrder,
}

fn write_vetting_summary(
    vetting: &CaseloadVetting,
    discovery: Option<&CaseloadDiscovery>,
    docket: Option<&CaseloadDocket>,
    evidence: Option<&CaseloadEvidence>,
    display: VettingDisplayOptions,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    let vetted = vetting.vetted_count();
    let contested = vetting.contested_count();
    let banner = if contested == 0 { "PASS" } else { "CONTESTED" };

    if discovery.is_some_and(|d| d.candidate_canons.is_empty()) && vetting.cases.is_empty() {
        return writeln!(
            stdout,
            "Vetting: {banner} (0 candidate canons matched filing; 0 cases vetted)"
        );
    }
    if docket.is_some_and(|d| d.active_docket.is_empty()) && vetting.cases.is_empty() {
        return writeln!(
            stdout,
            "Vetting: {banner} (0 active cases on docket; 0 cases vetted)"
        );
    }
    if evidence.is_some_and(|ev| ev.active_cases.is_empty()) && vetting.cases.is_empty() {
        return writeln!(
            stdout,
            "Vetting: {banner} (0 admissible exhibits; 0 cases vetted)"
        );
    }

    writeln!(
        stdout,
        "Vetting: {banner} ({vetted} vetted, {contested} contested at threshold {:.2})",
        display.threshold
    )?;
    let mut entries: Vec<_> = vetting
        .cases
        .iter()
        .filter(|(_, item)| display.verbose || item.vetting_status != VettingStatus::Vetted)
        .collect();
    if display.sort != SortOrder::Canon {
        entries.sort_by(|(a_ref, a), (b_ref, b)| {
            display.sort.cmp_by_score(
                a.vetting_score,
                a_ref.as_str(),
                b.vetting_score,
                b_ref.as_str(),
            )
        });
    }
    for (canon_ref, item) in entries {
        writeln!(
            stdout,
            "  - {canon_ref} [{}] (score: {:.2})",
            item.vetting_status.as_str(),
            item.vetting_score
        )?;
        writeln!(stdout, "      {}", item.vetting_summary)?;
        for span in &item.contested_spans {
            writeln!(
                stdout,
                "      span: {}:L{}..L{} (score: {:.2})",
                span.path, span.start_line, span.end_line, span.score
            )?;
        }
    }
    if contested > 0 {
        writeln!(
            stdout,
            "  Hint: Run `canon-clerk audit` to adjudicate contested case(s) with exception evaluation and line annotations."
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod sort_tests {
    use super::*;
    use crate::caseload::{CanonVettingAssessment, ContestedSpan};

    fn assert_in_order(haystack: &str, needles: &[&str]) {
        let mut cursor = 0usize;
        for needle in needles {
            let rel = haystack[cursor..]
                .find(needle)
                .unwrap_or_else(|| panic!("Expected '{needle}' after {cursor} in:\n{haystack}"));
            cursor += rel + needle.len();
        }
    }

    #[test]
    fn test_vet_render_sort_orders_cases_and_preserves_span_order() {
        let contested =
            |summary: &str, score: f64, spans: Vec<ContestedSpan>| CanonVettingAssessment {
                vetting_summary: summary.to_string(),
                vetting_score: score,
                exception_claim_score: None,
                construct_present_score: None,
                exception_satisfied_score: None,
                diff_triggered_score: None,
                evidence_sufficient_score: None,
                revet_outcome: None,
                vetting_status: VettingStatus::Contested,
                exhibit_scores: std::collections::BTreeMap::new(),
                contested_exhibits: vec![],
                contested_spans: spans,
            };
        let spans = vec![
            ContestedSpan {
                path: "src/lib.rs".to_string(),
                start_line: 10,
                end_line: 15,
                score: 0.65,
            },
            ContestedSpan {
                path: "src/lib.rs".to_string(),
                start_line: 40,
                end_line: 45,
                score: 0.12,
            },
        ];
        let cases = BTreeMap::from([
            (
                "a-borderline.canon.md".to_string(),
                contested("borderline", 0.72, vec![]),
            ),
            (
                "b-critical.canon.md".to_string(),
                contested("critical", 0.15, spans),
            ),
            (
                "c-medium.canon.md".to_string(),
                contested("medium", 0.45, vec![]),
            ),
        ]);
        let contested_cases = cases.keys().cloned().collect();
        let caseload = Caseload::default().with_vetting(CaseloadVetting {
            cases,
            vetted_cases: vec![],
            contested_cases,
            threshold: Some(0.80),
            exception_threshold: None,
            construct_present_threshold: None,
            exception_satisfied_threshold: None,
            diff_triggered_threshold: None,
            evidence_sufficient_threshold: None,
        });
        let wm = VetWatermarks::pre_populated(0.50, 0.50, 0.80);
        let env = BTreeMap::new();

        let mut stylish = Vec::new();
        let args = VetArgs {
            sort: SortOrder::ScoreAsc,
            ..Default::default()
        };
        render_vet_output(&args, &caseload, &wm, &env, &mut stylish).expect("render stylish");
        assert_in_order(
            std::str::from_utf8(&stylish).expect("utf8"),
            &[
                "b-critical.canon.md [contested] (score: 0.15)",
                "span: src/lib.rs:L10..L15 (score: 0.65)",
                "span: src/lib.rs:L40..L45 (score: 0.12)",
                "c-medium.canon.md [contested] (score: 0.45)",
                "a-borderline.canon.md [contested] (score: 0.72)",
            ],
        );

        let mut compact = Vec::new();
        let compact_args = VetArgs {
            format: VetFormat::Compact,
            sort: SortOrder::ScoreAsc,
            ..Default::default()
        };
        render_vet_output(&compact_args, &caseload, &wm, &env, &mut compact)
            .expect("render compact");
        let lines: Vec<&str> = std::str::from_utf8(&compact)
            .expect("utf8")
            .lines()
            .collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].starts_with("b-critical.canon.md\tcontested\t0.15\t"));
        assert!(lines[1].starts_with("c-medium.canon.md\tcontested\t0.45\t"));
        assert!(lines[2].starts_with("a-borderline.canon.md\tcontested\t0.72\t"));
    }
}
