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

use crate::common::{self, hermetic_command};
use canon_clerk::caseload::{
    AdmissibilityStatus, AnnotationLevel, ApprisalStatus, CanonAdjudication,
    CanonApprisalAssessment, CanonDocketAssessment, CanonVettingAssessment, Caseload,
    CaseloadApprisal, CaseloadDocket, CaseloadEvidence, CaseloadIntake, CaseloadVerdict,
    CaseloadVetting, CodeAnnotation, ColorabilityStatus, ContestedSpan, ExhibitAssessment,
    VerdictStatus, VettingStatus,
};
use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Output, Stdio};

fn run_with_caseload_stdin(
    args: &[&str],
    caseload: &Caseload,
    extra_env: &[(&str, &str)],
) -> Output {
    let payload = serde_json::to_string(caseload).expect("serialize caseload fixture");
    let mut cmd = hermetic_command();
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().expect("spawn canon-clerk");
    child
        .stdin
        .as_mut()
        .expect("stdin pipe")
        .write_all(payload.as_bytes())
        .expect("write caseload stdin");
    child.wait_with_output().expect("wait for canon-clerk")
}

fn run_stage(stage: &str, extra: &[&str], caseload: &Caseload) -> Output {
    let mut args = vec![stage, "--caseload", "-"];
    args.extend_from_slice(extra);
    run_with_caseload_stdin(&args, caseload, &[])
}

fn compact_lines(out: &Output) -> Vec<String> {
    std::str::from_utf8(&out.stdout)
        .expect("utf8")
        .lines()
        .map(ToOwned::to_owned)
        .collect()
}

fn assert_substrings_in_order(haystack: &str, needles: &[&str]) {
    let mut cursor = 0usize;
    for needle in needles {
        let Some(rel) = haystack[cursor..].find(needle) else {
            panic!("Expected '{needle}' after byte {cursor} in output:\n{haystack}");
        };
        cursor += rel + needle.len();
    }
}

fn docket_entry(summary: &str, score: f64) -> CanonDocketAssessment {
    CanonDocketAssessment {
        colorability_summary: summary.to_string(),
        colorability_score: score,
        colorability_status: ColorabilityStatus::Docketed,
    }
}

fn exhibit(
    path: &str,
    summary: &str,
    score: f64,
    status: AdmissibilityStatus,
) -> ExhibitAssessment {
    ExhibitAssessment {
        file_path: path.to_string(),
        admissibility_summary: summary.to_string(),
        admissibility_score: score,
        admissibility_status: status,
    }
}

fn contested_vet(summary: &str, score: f64, spans: Vec<ContestedSpan>) -> CanonVettingAssessment {
    CanonVettingAssessment {
        vetting_summary: summary.to_string(),
        vetting_score: score,
        exception_claim_score: None,
        vetting_status: VettingStatus::Contested,
        contested_exhibits: vec![],
        contested_spans: spans,
    }
}

fn failing_adjudication(
    canon_path: &str,
    summary: &str,
    score: f64,
    file: &str,
    line: usize,
) -> CanonAdjudication {
    CanonAdjudication {
        canon_path: canon_path.to_string(),
        compliance_summary: summary.to_string(),
        compliance_score: score,
        status: VerdictStatus::Fail,
        remediation: None,
        annotations: vec![CodeAnnotation {
            path: file.to_string(),
            start_line: line,
            end_line: line + 1,
            start_column: Some(1),
            end_column: None,
            annotation_level: AnnotationLevel::Failure,
            message: summary.to_string(),
            title: None,
        }],
    }
}

#[test]
fn test_sort_flag_docket_stylish_compact_and_json_canonical() {
    let cases = BTreeMap::from([
        ("a-mid.canon.md".to_string(), docket_entry("mid a", 0.70)),
        ("b-low.canon.md".to_string(), docket_entry("low b", 0.55)),
        ("c-mid.canon.md".to_string(), docket_entry("mid c", 0.70)),
        ("d-high.canon.md".to_string(), docket_entry("high d", 0.95)),
    ]);
    let active_docket: Vec<String> = cases.keys().cloned().collect();
    let caseload = Caseload::default()
        .with_intake(CaseloadIntake::default())
        .with_docket(CaseloadDocket {
            cases,
            active_docket,
            anomalies: vec![],
            threshold: Some(0.50),
        });

    let ws = common::TempCanonWorkspace::new("sort-docket");
    let out_caseload_path = ws.path().join("docket-out.json");
    let out_caseload_str = out_caseload_path.to_str().expect("utf8 path");

    // score-desc stylish (tie between a-mid and c-mid broken canonically)
    let desc_stylish = run_stage(
        "docket",
        &[
            "--sort",
            "score-desc",
            "--output-caseload",
            out_caseload_str,
        ],
        &caseload,
    );
    assert_eq!(desc_stylish.status.code(), Some(0));
    assert_substrings_in_order(
        &String::from_utf8_lossy(&desc_stylish.stdout),
        &[
            "d-high.canon.md",
            "a-mid.canon.md",
            "c-mid.canon.md",
            "b-low.canon.md",
        ],
    );

    // score-asc compact
    let asc_compact = run_stage(
        "docket",
        &["--format", "compact", "--sort", "score-asc"],
        &caseload,
    );
    assert_eq!(asc_compact.status.code(), Some(0));
    let lines = compact_lines(&asc_compact);
    assert_eq!(lines.len(), 4);
    assert!(lines[0].starts_with("b-low.canon.md\t"));
    assert!(lines[1].starts_with("a-mid.canon.md\t"));
    assert!(lines[2].starts_with("c-mid.canon.md\t"));
    assert!(lines[3].starts_with("d-high.canon.md\t"));

    // --format json and --output-caseload remain strictly canonical
    let desc_json = run_stage(
        "docket",
        &["--format", "json", "--sort", "score-desc"],
        &caseload,
    );
    assert_eq!(desc_json.status.code(), Some(0));
    let canonical = [
        "\"a-mid.canon.md\"",
        "\"b-low.canon.md\"",
        "\"c-mid.canon.md\"",
        "\"d-high.canon.md\"",
    ];
    assert_substrings_in_order(&String::from_utf8_lossy(&desc_json.stdout), &canonical);
    let saved_text = std::fs::read_to_string(&out_caseload_path).expect("read saved caseload");
    assert_substrings_in_order(&saved_text, &canonical);
}

#[test]
fn test_sort_flag_admit_two_level_stylish_and_global_compact() {
    let exhibits = BTreeMap::from([
        (
            "a-case.canon.md".to_string(),
            vec![
                exhibit("src/a_low.rs", "low", 0.55, AdmissibilityStatus::Admitted),
                exhibit(
                    "src/b_excluded.rs",
                    "excluded",
                    0.10,
                    AdmissibilityStatus::Excluded,
                ),
                exhibit("src/z_high.rs", "high", 0.90, AdmissibilityStatus::Admitted),
            ],
        ),
        (
            "b-case.canon.md".to_string(),
            vec![
                exhibit("src/m_mid.rs", "mid", 0.70, AdmissibilityStatus::Admitted),
                exhibit("src/n_top.rs", "top", 0.95, AdmissibilityStatus::Admitted),
            ],
        ),
    ]);
    let caseload = Caseload::default()
        .with_intake(CaseloadIntake::default())
        .with_evidence(CaseloadEvidence {
            exhibits,
            active_cases: vec!["a-case.canon.md".to_string(), "b-case.canon.md".to_string()],
            anomalies: vec![],
            threshold: Some(0.50),
        });

    // score-desc stylish: Case b (max 0.95) before Case a (max 0.90)
    let desc_stylish = run_with_caseload_stdin(
        &["admit", "--caseload", "-", "--sort", "score-desc"],
        &caseload,
        &[],
    );
    assert_eq!(desc_stylish.status.code(), Some(0));
    assert_substrings_in_order(
        &String::from_utf8_lossy(&desc_stylish.stdout),
        &[
            "Case: b-case.canon.md",
            "src/n_top.rs [score: 0.95]",
            "src/m_mid.rs [score: 0.70]",
            "Case: a-case.canon.md",
            "src/z_high.rs [score: 0.90]",
            "src/a_low.rs [score: 0.55]",
        ],
    );

    // score-asc stylish: Case a (min 0.55) before Case b (min 0.70)
    let asc_stylish = run_with_caseload_stdin(
        &["admit", "--caseload", "-", "--sort", "score-asc"],
        &caseload,
        &[],
    );
    assert_eq!(asc_stylish.status.code(), Some(0));
    assert_substrings_in_order(
        &String::from_utf8_lossy(&asc_stylish.stdout),
        &[
            "Case: a-case.canon.md",
            "src/a_low.rs [score: 0.55]",
            "src/z_high.rs [score: 0.90]",
            "Case: b-case.canon.md",
            "src/m_mid.rs [score: 0.70]",
            "src/n_top.rs [score: 0.95]",
        ],
    );

    // score-desc compact: global flat rows across both cases
    let desc_compact = run_stage(
        "admit",
        &["--format", "compact", "--sort", "score-desc"],
        &caseload,
    );
    assert_eq!(desc_compact.status.code(), Some(0));
    let lines = compact_lines(&desc_compact);
    assert_eq!(lines.len(), 5);
    assert!(lines[0].starts_with("b-case.canon.md\tsrc/n_top.rs\t"));
    assert!(lines[1].starts_with("a-case.canon.md\tsrc/z_high.rs\t"));
    assert!(lines[2].starts_with("b-case.canon.md\tsrc/m_mid.rs\t"));
    assert!(lines[3].starts_with("a-case.canon.md\tsrc/a_low.rs\t"));
    assert!(lines[4].starts_with("a-case.canon.md\tsrc/b_excluded.rs\t"));
}

#[test]
fn test_sort_flag_vet_preserves_span_order_and_sorts_cases() {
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
            contested_vet("borderline", 0.72, vec![]),
        ),
        (
            "b-critical.canon.md".to_string(),
            contested_vet("critical", 0.15, spans),
        ),
        (
            "c-medium.canon.md".to_string(),
            contested_vet("medium", 0.45, vec![]),
        ),
    ]);
    let contested_cases: Vec<String> = cases.keys().cloned().collect();
    let caseload = Caseload::default()
        .with_intake(CaseloadIntake::default())
        .with_vetting(CaseloadVetting {
            cases,
            vetted_cases: vec![],
            contested_cases,
            threshold: Some(0.80),
            exception_threshold: None,
        });

    let asc_stylish = run_with_caseload_stdin(
        &["vet", "--caseload", "-", "--sort", "score-asc"],
        &caseload,
        &[],
    );
    assert_eq!(asc_stylish.status.code(), Some(1));
    assert_substrings_in_order(
        &String::from_utf8_lossy(&asc_stylish.stdout),
        &[
            "b-critical.canon.md [contested] (score: 0.15)",
            "span: src/lib.rs:L10..L15 (score: 0.65)",
            "span: src/lib.rs:L40..L45 (score: 0.12)",
            "c-medium.canon.md [contested] (score: 0.45)",
            "a-borderline.canon.md [contested] (score: 0.72)",
        ],
    );

    let asc_compact = run_stage(
        "vet",
        &["--format", "compact", "--sort", "score-asc"],
        &caseload,
    );
    assert_eq!(asc_compact.status.code(), Some(1));
    let lines = compact_lines(&asc_compact);
    assert_eq!(lines.len(), 3);
    assert!(lines[0].starts_with("b-critical.canon.md\tcontested\t0.15\t"));
    assert!(lines[1].starts_with("c-medium.canon.md\tcontested\t0.45\t"));
    assert!(lines[2].starts_with("a-borderline.canon.md\tcontested\t0.72\t"));
}

#[test]
fn test_sort_flag_audit_stylish_compact_and_github_remains_canonical() {
    let verdict = CaseloadVerdict::from_adjudications(vec![
        failing_adjudication("a-mild.canon.md", "mild fail", 0.45, "src/a.rs", 1),
        failing_adjudication("b-severe.canon.md", "severe fail", 0.10, "src/b.rs", 5),
    ]);
    let caseload = Caseload::default()
        .with_intake(CaseloadIntake::default())
        .with_verdict(verdict);

    let asc_stylish = run_stage(
        "audit",
        &["--format", "stylish", "--sort", "score-asc"],
        &caseload,
    );
    assert_eq!(asc_stylish.status.code(), Some(1));
    assert_substrings_in_order(
        &String::from_utf8_lossy(&asc_stylish.stdout),
        &["b-severe.canon.md", "a-mild.canon.md"],
    );

    let asc_compact = run_stage(
        "audit",
        &["--format", "compact", "--sort", "score-asc"],
        &caseload,
    );
    assert_eq!(asc_compact.status.code(), Some(1));
    let lines = compact_lines(&asc_compact);
    assert_eq!(lines.len(), 2);
    assert!(lines[0].contains("b-severe.canon.md"));
    assert!(lines[1].contains("a-mild.canon.md"));

    // github format + GITHUB_STEP_SUMMARY remain strictly canonical
    let ws = common::TempCanonWorkspace::new("sort-audit-github");
    let summary_path = ws.path().join("step-summary.md");
    let summary_str = summary_path.to_str().expect("utf8 path");
    let gh_out = run_with_caseload_stdin(
        &[
            "audit",
            "--caseload",
            "-",
            "--format",
            "github",
            "--sort",
            "score-asc",
        ],
        &caseload,
        &[("GITHUB_STEP_SUMMARY", summary_str)],
    );
    assert_eq!(gh_out.status.code(), Some(1));
    let gh_lines: Vec<&str> = std::str::from_utf8(&gh_out.stdout)
        .expect("utf8")
        .lines()
        .collect();
    assert_eq!(gh_lines.len(), 2);
    assert!(gh_lines[0].contains("a-mild.canon.md"));
    assert!(gh_lines[1].contains("b-severe.canon.md"));
    let summary_md = std::fs::read_to_string(&summary_path).expect("read step summary");
    assert_substrings_in_order(&summary_md, &["a-mild.canon.md", "b-severe.canon.md"]);
}

#[test]
fn test_sort_flag_apprise_and_invalid_values() {
    let assessments = BTreeMap::from([
        (
            "a-low.canon.md".to_string(),
            CanonApprisalAssessment {
                apprisal_summary: "low".to_string(),
                apprisal_score: 0.60,
                apprisal_status: ApprisalStatus::Applicable,
            },
        ),
        (
            "b-high.canon.md".to_string(),
            CanonApprisalAssessment {
                apprisal_summary: "high".to_string(),
                apprisal_score: 0.92,
                apprisal_status: ApprisalStatus::Applicable,
            },
        ),
    ]);
    let intake = CaseloadIntake {
        intent: Some("Add sorting flag".to_string()),
        ..Default::default()
    };
    let caseload = Caseload::default()
        .with_intake(intake)
        .with_apprisal(CaseloadApprisal {
            assessments,
            threshold: Some(0.50),
        });

    let desc_stylish = run_with_caseload_stdin(
        &["apprise", "--caseload", "-", "--sort", "score-desc"],
        &caseload,
        &[],
    );
    assert_eq!(desc_stylish.status.code(), Some(0));
    assert_substrings_in_order(
        &String::from_utf8_lossy(&desc_stylish.stdout),
        &["b-high.canon.md", "a-low.canon.md"],
    );

    let asc_compact = run_stage(
        "apprise",
        &["--format", "compact", "--sort", "score-asc"],
        &caseload,
    );
    assert_eq!(asc_compact.status.code(), Some(0));
    let lines = compact_lines(&asc_compact);
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with("a-low.canon.md\t"));
    assert!(lines[1].starts_with("b-high.canon.md\t"));

    // Invalid --sort value and unscored stages exit 2
    for argv in [
        &["vet", "--sort", "bogus"][..],
        &["survey", "--sort", "score-desc"][..],
        &["classify", "--sort", "score-desc", "test intent"][..],
    ] {
        let out = hermetic_command().args(argv).output().expect("run cli");
        assert_eq!(out.status.code(), Some(2), "expected exit 2 for {argv:?}");
    }
}
