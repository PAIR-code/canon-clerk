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

#[test]
fn test_vet_truth_table_fixture_projects_all_24_cases_into_five_sankey_buckets() {
    let fixture = fixture_path();
    assert!(
        fixture.is_file(),
        "expected committed fixture at {}",
        fixture.display()
    );

    // 1. Verify structured JSON projection (--json) and exact 24-case counts.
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
    assert_eq!(
        canons.len(),
        24,
        "fixture must contain all 24 truth-table cases"
    );
    let with_exception_clause = canons
        .iter()
        .filter(|c| {
            c.get("vet_exception_satisfied_score")
                .is_some_and(|v| !v.is_null())
        })
        .count();
    let without_exception_clause = canons.len() - with_exception_clause;
    assert_eq!(
        with_exception_clause, 16,
        "16 cases declare Exception clauses"
    );
    assert_eq!(
        without_exception_clause, 8,
        "8 cases omit Exception clauses"
    );

    let funnel = &model["funnel"];
    assert_eq!(funnel["corpus_count"], 30);
    assert_eq!(funnel["untriggered"], 6);
    assert_eq!(funnel["candidates"], 24);
    assert_eq!(funnel["docketed"], 24);
    assert_eq!(funnel["admitted_cases"], 24);
    assert_eq!(funnel["vetted"], 18);
    assert_eq!(funnel["contested"], 6);
    assert_eq!(funnel["vet_insufficient_evidence"], 2);
    assert_eq!(funnel["vet_unverified_exception"], 4);
    assert_eq!(funnel["vet_prima_facie_compliant"], 3);
    assert_eq!(funnel["vet_exception_satisfied"], 3);
    assert_eq!(funnel["vet_de_facto_compliant"], 12);
    assert_eq!(funnel["audit_passed"], 3);
    assert_eq!(funnel["audit_failed"], 3);
    assert_eq!(funnel["audit_insufficient_passed"], 1);
    assert_eq!(funnel["audit_insufficient_failed"], 1);
    assert_eq!(funnel["audit_exception_passed"], 2);
    assert_eq!(funnel["audit_exception_failed"], 2);

    // 2. Verify self-contained HTML Sankey renders all 5 vet bars, semantic colors, and 4 audit ribbons.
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
    for label in [
        ">insufficient evidence<",
        ">unverified exception<",
        ">prima facie compliant<",
        ">exception satisfied<",
        ">de facto compliant<",
    ] {
        assert!(html.contains(label), "HTML Sankey missing vet bar {label}");
    }
    for tip in [
        "1 insufficient-evidence trial(s) failed compliance",
        "1 insufficient-evidence trial(s) passed compliance",
        "2 unverified-exception trial(s) failed compliance",
        "2 unverified-exception trial(s) passed compliance",
    ] {
        assert!(html.contains(tip), "HTML Sankey missing audit link {tip}");
    }
}
