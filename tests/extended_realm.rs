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
    execute_discover, extended_canons, standard_canons,
};
use std::collections::BTreeMap;

fn base_extended_workspace() -> WorkspaceSnapshot {
    let local_canon =
        "---\ntrigger-policy-chain:\n  - allow: \"**/*.md\"\n---\nDocs MUST be clear.";
    WorkspaceSnapshot::new()
        .with_standard()
        .with_extended()
        .with_file_content("README.md", "# Example\n")
        .with_file_content("packages/docs/README.md", "# Docs\n")
        .with_canon_markdown(
            local_canon,
            &ParseCanonOptions::with_source_ref(".canons/local-docs.canon.md"),
        )
}

mod policy_activation_and_isolation {
    use super::*;

    #[test]
    fn test_extended_realm_default_off_opt_in_and_cli_isolation() {
        let base_ws = base_extended_workspace();
        let total_universe = 1 + standard_canons().len() + extended_canons().len();
        let default_active = 1 + standard_canons().len();
        let readme_pack_count = extended_canons()
            .iter()
            .filter(|e| e.domain == "readme-authoring")
            .count();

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

        let ws_root_allow = base_ws.with_policy_file(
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

        let disc_no_builtins = execute_discover(
            &DiscoverOptions {
                all_canons: true,
                include_standard_canons: false,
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
                .all(|c| !c.starts_with("standard:"))
        );
        assert_eq!(
            disc_no_builtins.candidate_canons.len(),
            1 + readme_pack_count
        );

        let mut inline_canons = BTreeMap::new();
        inline_canons.insert(
            "inline:ad-hoc".to_string(),
            "Code MUST be clear.".to_string(),
        );
        let disc_inline_only = execute_discover(
            &DiscoverOptions {
                all_canons: true,
                include_standard_canons: false,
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
    }
}

mod cli_overrides_and_child_scopes {
    use super::*;

    #[test]
    fn test_extended_realm_cli_overrides_and_monorepo_child_scope_anchoring() {
        let base_ws = base_extended_workspace();
        let default_active = 1 + standard_canons().len();
        let readme_pack_count = extended_canons()
            .iter()
            .filter(|e| e.domain == "readme-authoring")
            .count();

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

        let ws_child_allow = base_ws
            .with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - allow: \"**/*.md\"\n---\nExtended docs MUST be clear.",
                &ParseCanonOptions::with_source_ref("extended:demo/child-scoped-docs"),
            )
            .with_policy_file(
                "packages/docs/.canons/policy-chains.yaml",
                "canon-policy-chain:\n  - allow: \"extended:demo/**\"\n",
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
                .all(|c| !c.starts_with("extended:"))
        );
        assert_eq!(disc_child_plenary.corpus_count, Some(default_active + 1));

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
                .contains(&"extended:demo/child-scoped-docs".to_string())
        );
        assert!(
            disc_child_triggered.candidate_canons.len()
                <= disc_child_triggered.corpus_count.unwrap_or(0)
        );
    }
}
