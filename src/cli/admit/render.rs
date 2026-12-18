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

//! Terminal Funnel Provenance receipt and `stylish`/`compact`/`json` output formatters for `canon-clerk admit`.

use super::{AdmitArgs, AdmitFormat};
use crate::caseload::{
    Caseload, CaseloadDiscovery, CaseloadDocket, CaseloadEvidence, HeuristicNode,
};
use crate::cli::CliError;
use crate::cli::args::SortOrder;
use crate::cli::provenance::{
    StageDisposition, write_admit_provenance, write_closure_configure_provenance,
    write_discover_provenance, write_docket_provenance, write_filing_intake_provenance,
    write_validate_provenance,
};
use std::io::Write;

/// Complete provenance watermarks across the `[intake, discover, validate, configure, docket, admit]` closure.
#[derive(Debug, Clone, Copy)]
pub(super) struct AdmitWatermarks {
    pub intake: StageDisposition,
    pub discover: StageDisposition,
    pub validate: StageDisposition,
    pub configure: StageDisposition,
    pub docket: StageDisposition,
    pub admit: StageDisposition,
    pub total_workspace_canons: Option<usize>,
    pub docket_threshold: f64,
    pub admit_threshold: f64,
}

pub(super) fn render_admit_output(
    args: &AdmitArgs,
    caseload: &Caseload,
    watermarks: &AdmitWatermarks,
    stdout: &mut dyn Write,
) -> Result<(), CliError> {
    let effective_format = if args.io.json {
        AdmitFormat::Json
    } else {
        args.format
    };

    match effective_format {
        AdmitFormat::Json => {
            let serialized = serde_json::to_string_pretty(caseload).map_err(|err| {
                CliError::runtime(format!("Failed to serialize Caseload JSON: {err}"))
            })?;
            writeln!(stdout, "{serialized}")
                .map_err(|err| CliError::runtime(format!("Failed to write to stdout: {err}")))?;
        }
        AdmitFormat::Compact => {
            if let Some(evidence) = &caseload.evidence {
                render_compact_output(evidence, args.sort, stdout).map_err(|err| {
                    CliError::runtime(format!("Failed to write compact output: {err}"))
                })?;
            }
        }
        AdmitFormat::Stylish => {
            render_stylish_output(caseload, watermarks, args.sort, stdout).map_err(|err| {
                CliError::runtime(format!("Failed to write stylish output: {err}"))
            })?;
        }
    }

    Ok(())
}

fn render_compact_output(
    evidence: &CaseloadEvidence,
    sort: SortOrder,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    let mut rows: Vec<_> = evidence
        .exhibits
        .iter()
        .flat_map(|(canon_ref, items)| items.iter().map(move |item| (canon_ref.as_str(), item)))
        .collect();
    if sort != SortOrder::Canon {
        rows.sort_by(|(a_canon, a_item), (b_canon, b_item)| {
            sort.cmp_by_score(
                a_item.admissibility_score,
                (*a_canon, a_item.file_path.as_str()),
                b_item.admissibility_score,
                (*b_canon, b_item.file_path.as_str()),
            )
        });
    }
    for (canon_ref, item) in rows {
        let single_line_summary = item
            .admissibility_summary
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        writeln!(
            stdout,
            "{canon_ref}\t{}\t{}\t{:.2}\t{single_line_summary}",
            item.file_path,
            item.admissibility_status.as_str(),
            item.admissibility_score
        )?;
    }
    Ok(())
}

fn render_stylish_output(
    caseload: &Caseload,
    wm: &AdmitWatermarks,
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
        &[HeuristicNode::Docket, HeuristicNode::Admit],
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
    writeln!(stdout)?;

    if let Some(evidence) = &caseload.evidence {
        write_evidence_manifest_summary(
            evidence,
            caseload.discovery.as_ref(),
            caseload.docket.as_ref(),
            wm.admit_threshold,
            sort,
            stdout,
        )?;
    }

    Ok(())
}

fn write_evidence_manifest_summary(
    evidence: &CaseloadEvidence,
    discovery: Option<&CaseloadDiscovery>,
    docket: Option<&CaseloadDocket>,
    threshold: f64,
    sort: SortOrder,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    let admitted = evidence.admitted_exhibit_count();
    let excluded = evidence.excluded_exhibit_count();
    let active_cases = evidence.active_cases.len();
    writeln!(
        stdout,
        "Evidence Manifest ({admitted} admitted, {excluded} excluded across {active_cases} active case(s)):"
    )?;

    if discovery.is_some_and(|d| d.candidate_canons.is_empty()) && evidence.exhibits.is_empty() {
        return writeln!(
            stdout,
            "  0 candidate canons matched filing; 0 exhibits screened."
        );
    }

    if docket.is_some_and(|d| d.active_docket.is_empty()) && evidence.exhibits.is_empty() {
        return writeln!(
            stdout,
            "  0 active cases on docket; 0 exhibits screened (downstream audit pruned)."
        );
    }

    if evidence.active_cases.is_empty() {
        return writeln!(
            stdout,
            "  0 admissible exhibits at threshold {threshold:.2}; all active cases dismissed without trial (downstream audit pruned)."
        );
    }

    let mut cases: Vec<_> = evidence
        .active_cases
        .iter()
        .map(|canon_ref| {
            let mut admitted_items = evidence.admitted_exhibits_for(canon_ref);
            if sort != SortOrder::Canon {
                admitted_items.sort_by(|a, b| {
                    sort.cmp_by_score(
                        a.admissibility_score,
                        a.file_path.as_str(),
                        b.admissibility_score,
                        b.file_path.as_str(),
                    )
                });
            }
            let case_score =
                sort.aggregate_score(admitted_items.iter().map(|item| item.admissibility_score));
            (canon_ref.as_str(), case_score, admitted_items)
        })
        .collect();
    if sort != SortOrder::Canon {
        cases.sort_by(|(a_canon, a_score, _), (b_canon, b_score, _)| {
            sort.cmp_by_score(*a_score, *a_canon, *b_score, *b_canon)
        });
    }

    for (canon_ref, _, admitted_items) in cases {
        writeln!(
            stdout,
            "  Case: {canon_ref} ({} admitted):",
            admitted_items.len()
        )?;
        for item in admitted_items {
            writeln!(
                stdout,
                "    - {} [score: {:.2}]",
                item.file_path, item.admissibility_score
            )?;
            writeln!(stdout, "        {}", item.admissibility_summary)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod sort_tests {
    use super::*;
    use crate::caseload::{AdmissibilityStatus, ExhibitAssessment};
    use std::collections::BTreeMap;

    fn assert_in_order(haystack: &str, needles: &[&str]) {
        let mut cursor = 0usize;
        for needle in needles {
            let rel = haystack[cursor..]
                .find(needle)
                .unwrap_or_else(|| panic!("Expected '{needle}' after {cursor} in:\n{haystack}"));
            cursor += rel + needle.len();
        }
    }

    fn sample_admit_caseload() -> Caseload {
        let ex = |path: &str, score: f64, status: AdmissibilityStatus| ExhibitAssessment {
            file_path: path.to_string(),
            admissibility_summary: path.to_string(),
            admissibility_score: score,
            admissibility_status: status,
            chunks: Vec::new(),
        };
        let exhibits = BTreeMap::from([
            (
                "a-case.canon.md".to_string(),
                vec![
                    ex("src/a_low.rs", 0.55, AdmissibilityStatus::Admitted),
                    ex("src/b_excluded.rs", 0.10, AdmissibilityStatus::Excluded),
                    ex("src/z_high.rs", 0.90, AdmissibilityStatus::Admitted),
                ],
            ),
            (
                "b-case.canon.md".to_string(),
                vec![
                    ex("src/m_mid.rs", 0.70, AdmissibilityStatus::Admitted),
                    ex("src/n_top.rs", 0.95, AdmissibilityStatus::Admitted),
                ],
            ),
        ]);
        Caseload::default().with_evidence(CaseloadEvidence {
            exhibits,
            active_cases: vec!["a-case.canon.md".to_string(), "b-case.canon.md".to_string()],
            anomalies: vec![],
            threshold: Some(0.50),
        })
    }

    #[test]
    fn test_admit_render_two_level_stylish_and_global_compact_sort() {
        let caseload = sample_admit_caseload();
        let wm = AdmitWatermarks {
            intake: StageDisposition::PrePopulated,
            discover: StageDisposition::PrePopulated,
            validate: StageDisposition::PrePopulated,
            configure: StageDisposition::PrePopulated,
            docket: StageDisposition::PrePopulated,
            admit: StageDisposition::PrePopulated,
            total_workspace_canons: None,
            docket_threshold: 0.50,
            admit_threshold: 0.50,
        };

        let mut desc_buf = Vec::new();
        let desc_args = AdmitArgs {
            sort: SortOrder::ScoreDesc,
            ..Default::default()
        };
        render_admit_output(&desc_args, &caseload, &wm, &mut desc_buf).expect("render desc");
        assert_in_order(
            std::str::from_utf8(&desc_buf).expect("utf8"),
            &[
                "Case: b-case.canon.md",
                "src/n_top.rs [score: 0.95]",
                "src/m_mid.rs [score: 0.70]",
                "Case: a-case.canon.md",
                "src/z_high.rs [score: 0.90]",
                "src/a_low.rs [score: 0.55]",
            ],
        );

        let mut asc_buf = Vec::new();
        let asc_args = AdmitArgs {
            sort: SortOrder::ScoreAsc,
            ..Default::default()
        };
        render_admit_output(&asc_args, &caseload, &wm, &mut asc_buf).expect("render asc");
        assert_in_order(
            std::str::from_utf8(&asc_buf).expect("utf8"),
            &[
                "Case: a-case.canon.md",
                "src/a_low.rs [score: 0.55]",
                "src/z_high.rs [score: 0.90]",
                "Case: b-case.canon.md",
                "src/m_mid.rs [score: 0.70]",
                "src/n_top.rs [score: 0.95]",
            ],
        );

        let mut compact = Vec::new();
        let compact_args = AdmitArgs {
            format: AdmitFormat::Compact,
            sort: SortOrder::ScoreDesc,
            ..Default::default()
        };
        render_admit_output(&compact_args, &caseload, &wm, &mut compact).expect("render compact");
        let lines: Vec<&str> = std::str::from_utf8(&compact)
            .expect("utf8")
            .lines()
            .collect();
        assert_eq!(lines.len(), 5);
        assert!(lines[0].starts_with("b-case.canon.md\tsrc/n_top.rs\t"));
        assert!(lines[1].starts_with("a-case.canon.md\tsrc/z_high.rs\t"));
        assert!(lines[2].starts_with("b-case.canon.md\tsrc/m_mid.rs\t"));
        assert!(lines[3].starts_with("a-case.canon.md\tsrc/a_low.rs\t"));
        assert!(lines[4].starts_with("a-case.canon.md\tsrc/b_excluded.rs\t"));
    }
}
