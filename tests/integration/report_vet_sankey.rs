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

use crate::common::hermetic_command;
use serde_json::Value;
use std::path::PathBuf;

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("caseload-vet-truth-table.json")
}

fn assert_funnel_fields(funnel: &Value, expected: &[(&str, u64)]) {
    for &(field, count) in expected {
        assert_eq!(funnel[field], count, "unexpected funnel.{field}");
    }
}

#[test]
fn test_vet_truth_table_fixture_json_funnel_counts() {
    let fixture = fixture_path();
    let json_out = hermetic_command()
        .args(["report", fixture.to_str().expect("utf8 path"), "--json"])
        .output()
        .expect("run canon-clerk report --json");
    assert!(
        json_out.status.success(),
        "report --json failed: {}",
        String::from_utf8_lossy(&json_out.stderr)
    );
    let model: Value =
        serde_json::from_slice(&json_out.stdout).expect("valid ReportModel JSON on stdout");

    let canons = model["canons"].as_array().expect("canons array");
    let with_exception = canons
        .iter()
        .filter(|c| {
            c.get("vet_exception_satisfied_score")
                .is_some_and(|v| !v.is_null())
        })
        .count();
    assert_eq!((canons.len(), with_exception), (24, 16));

    assert_funnel_fields(
        &model["funnel"],
        &[
            ("corpus_count", 30),
            ("untriggered", 6),
            ("candidates", 24),
            ("docketed", 24),
            ("admitted_cases", 24),
            ("vetted", 18),
            ("contested", 6),
            ("vet_insufficient_evidence", 2),
            ("vet_unverified_exception", 4),
            ("vet_prima_facie_compliant", 3),
            ("vet_exception_satisfied", 3),
            ("vet_de_facto_compliant", 12),
            ("audit_passed", 3),
            ("audit_failed", 3),
            ("audit_insufficient_passed", 1),
            ("audit_insufficient_failed", 1),
            ("audit_exception_passed", 2),
            ("audit_exception_failed", 2),
        ],
    );
}

#[test]
fn test_vet_truth_table_fixture_html_sankey_bars_and_links() {
    let fixture = fixture_path();
    let html_out = hermetic_command()
        .args(["report", fixture.to_str().expect("utf8 path")])
        .output()
        .expect("run canon-clerk report html");
    assert!(
        html_out.status.success(),
        "report html failed: {}",
        String::from_utf8_lossy(&html_out.stderr)
    );
    let html = String::from_utf8(html_out.stdout).expect("utf8 html");
    assert!(html.contains("aria-label=\"Caseload Sieve Sankey\""));
    for needle in [
        ">insufficient evidence<",
        ">unverified exception<",
        ">prima facie compliant<",
        ">exception satisfied<",
        ">de facto compliant<",
        "1 insufficient-evidence trial(s) failed compliance",
        "1 insufficient-evidence trial(s) passed compliance",
        "2 unverified-exception trial(s) failed compliance",
        "2 unverified-exception trial(s) passed compliance",
    ] {
        assert!(html.contains(needle), "HTML Sankey missing {needle}");
    }
}
