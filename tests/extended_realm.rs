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

use canon_clerk::{
    Caseload, CaseloadIntake, DiscoverOptions, ParseCanonOptions, WorkspaceSnapshot,
    builtin_canons, execute_discover, extended_canons,
};
use std::collections::BTreeMap;

#[test]
fn test_extended_realm_default_off_policy_opt_in_counts_and_cli_precedence() {
    let local_canon =
        "---\ntrigger-policy-chain:\n  - allow: \"**/*.md\"\n---\nDocs MUST be clear.";
    let base_ws = WorkspaceSnapshot::new()
        .with_builtins()
        .with_extended()
        .with_file_content("README.md", "# Example\n")
        .with_file_content("packages/docs/README.md", "# Docs\n")
        .with_canon_markdown(
            local_canon,
            &ParseCanonOptions::with_source_ref(".canons/local-docs.canon.md"),
        );

    let total_universe = 1 + builtin_canons().len() + extended_canons().len();
    let default_active = 1 + builtin_canons().len();

    // 1. Default-off suppression without policy file: extended canons excluded from corpus_count & candidates
    let disc_default = execute_discover(
        &DiscoverOptions {
            all_canons: true,
            ..DiscoverOptions::default()
        },
        Caseload::new(),
        &base_ws,
    )
    .expect("discover default all-canons")
    .discovery
    .expect("discovery");

    assert_eq!(disc_default.universe_count, Some(total_universe));
    assert_eq!(disc_default.corpus_count, Some(default_active));
    assert_eq!(disc_default.candidate_canons.len(), default_active);
    assert!(
        disc_default
            .candidate_canons
            .iter()
            .all(|c| !c.starts_with("extended:"))
    );

    // 2. Root policy enabling extended:readme-authoring/** activates them in both triggered and --all-canons
    let readme_pack_count = extended_canons()
        .iter()
        .filter(|e| e.domain == "readme-authoring")
        .count();
    let ws_root_allow = base_ws.clone().with_policy_file(
        ".canons/policy-chains.yaml",
        "canon-policy-chain:\n  - allow: \"extended:readme-authoring/**\"\n",
    );

    let disc_root_all = execute_discover(
        &DiscoverOptions {
            all_canons: true,
            ..DiscoverOptions::default()
        },
        Caseload::new(),
        &ws_root_allow,
    )
    .expect("discover root-enabled all-canons")
    .discovery
    .expect("discovery");
    assert_eq!(disc_root_all.universe_count, Some(total_universe));
    assert_eq!(
        disc_root_all.corpus_count,
        Some(default_active + readme_pack_count)
    );
    assert_eq!(
        disc_root_all.candidate_canons.len(),
        default_active + readme_pack_count
    );

    // 3. --no-builtins excludes builtin:* only and preserves policy-enabled extended:* canons
    let disc_no_builtins = execute_discover(
        &DiscoverOptions {
            all_canons: true,
            include_builtins: false,
            ..DiscoverOptions::default()
        },
        Caseload::new(),
        &ws_root_allow,
    )
    .expect("discover --no-builtins")
    .discovery
    .expect("discovery");
    assert!(
        disc_no_builtins
            .candidate_canons
            .iter()
            .all(|c| !c.starts_with("builtin:"))
    );
    assert!(
        disc_no_builtins
            .candidate_canons
            .iter()
            .any(|c| c.starts_with("extended:readme-authoring/"))
    );
    assert_eq!(
        disc_no_builtins.candidate_canons.len(),
        1 + readme_pack_count
    );

    // 4. Solo --canon-name remains isolated to inline canon and does not pull in policy-enabled extended:*
    let mut inline_canons = BTreeMap::new();
    inline_canons.insert(
        "inline:ad-hoc".to_string(),
        "Code MUST be clear.".to_string(),
    );
    let disc_inline_only = execute_discover(
        &DiscoverOptions {
            all_canons: true,
            include_builtins: false,
            include_workspace_canons: false,
            inline_canons,
            ..DiscoverOptions::default()
        },
        Caseload::new(),
        &ws_root_allow,
    )
    .expect("discover solo inline")
    .discovery
    .expect("discovery");
    assert_eq!(
        disc_inline_only.candidate_canons,
        vec!["inline:ad-hoc".to_string()]
    );

    // 5. CLI --canon extended:readme-authoring (bare domain prefix) and --canon extended:** override default-off
    let disc_cli_domain = execute_discover(
        &DiscoverOptions {
            all_canons: true,
            canon_patterns: vec!["extended:readme-authoring".to_string()],
            ..DiscoverOptions::default()
        },
        Caseload::new(),
        &base_ws,
    )
    .expect("discover --canon extended:readme-authoring")
    .discovery
    .expect("discovery");
    assert_eq!(disc_cli_domain.candidate_canons.len(), readme_pack_count);
    assert_eq!(disc_cli_domain.corpus_count, Some(readme_pack_count));

    let disc_cli_all_ext = execute_discover(
        &DiscoverOptions {
            all_canons: true,
            canon_patterns: vec!["extended:**".to_string()],
            ..DiscoverOptions::default()
        },
        Caseload::new(),
        &base_ws,
    )
    .expect("discover --canon extended:**")
    .discovery
    .expect("discovery");
    assert_eq!(
        disc_cli_all_ext.candidate_canons.len(),
        extended_canons().len()
    );

    // 6. Monorepo child-scope allow: applies to file-triggered runs under child scope, NOT root-anchored --all-canons
    let ws_child_allow = base_ws.clone().with_policy_file(
        "packages/docs/.canons/policy-chains.yaml",
        "canon-policy-chain:\n  - allow: \"extended:readme-authoring/**\"\n",
    );
    let disc_child_plenary = execute_discover(
        &DiscoverOptions {
            all_canons: true,
            ..DiscoverOptions::default()
        },
        Caseload::new(),
        &ws_child_allow,
    )
    .expect("discover child-allow plenary")
    .discovery
    .expect("discovery");
    assert!(
        disc_child_plenary
            .candidate_canons
            .iter()
            .all(|c| !c.starts_with("extended:")),
        "child-scope allow must not activate root-anchored --all-canons"
    );
    // corpus_count still includes child-scope-enabled extended canons so candidates <= corpus_count on child PRs
    assert_eq!(
        disc_child_plenary.corpus_count,
        Some(default_active + readme_pack_count)
    );

    let disc_child_triggered = execute_discover(
        &DiscoverOptions::default(),
        Caseload::new().with_intake(CaseloadIntake {
            target_paths: vec!["packages/docs/README.md".to_string()],
            ..CaseloadIntake::default()
        }),
        &ws_child_allow,
    )
    .expect("discover child-allow triggered")
    .discovery
    .expect("discovery");
    assert!(
        disc_child_triggered
            .candidate_canons
            .iter()
            .any(|c| c.starts_with("extended:readme-authoring/")),
        "child-scope allow must activate extended canons for files under packages/docs/"
    );
    assert!(
        disc_child_triggered.candidate_canons.len()
            <= disc_child_triggered.corpus_count.unwrap_or(0)
    );
}
