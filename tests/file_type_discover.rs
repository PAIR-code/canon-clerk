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

//! Parity integration tests for `file-type:` qualifiers in `trigger-policy-chain` (`SPEC.md` §4.2.3).

mod discover_parity {
    use canon_clerk::canon::ParseCanonOptions;
    use canon_clerk::caseload::{Caseload, CaseloadIntake};
    use canon_clerk::discover::{DiscoverOptions, WorkspaceSnapshot, execute_discover};

    fn build_parity_workspace() -> WorkspaceSnapshot {
        WorkspaceSnapshot::new()
            .with_file_content("scripts/deploy", "#!/usr/bin/env bash\necho ok\n")
            .with_file_content("bin/custom", "#!/usr/bin/env custom-tool\nrun\n")
            .with_file_content("notes", "plain extensionless notes\n")
            .with_file_content("pkg/api.go", "// Greet returns a greeting.\npackage pkg\n")
            .with_file_content("app/main.py", "\"\"\"Module doc.\"\"\"\nprint('hi')\n")
            .with_file_content("src/lib.rs", "/// Public doc.\npub fn f() {}\n")
            .with_file_content("web/app.ts", "export const x = 1;\n")
            .with_file_content("README.md", "# Title\n")
            .with_file_content("ci.yaml", "name: ci\n")
            .with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: programming\n---\nProgramming files MUST stay clean.",
                &ParseCanonOptions::with_source_ref(".canons/prog-only.canon.md"),
            )
            .with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: static-typed\n---\nStatic-typed files MUST use enums.",
                &ParseCanonOptions::with_source_ref(".canons/static-only.canon.md"),
            )
            .with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: shell\n---\nShell scripts MUST quote variables.",
                &ParseCanonOptions::with_source_ref(".canons/shell-only.canon.md"),
            )
            .with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: go\n    match-str: \"//\"\n  - allow: all\n    file-type: programming\n    match-str: [\"///\", \"//!\", \"/**\", \"\\\"\\\"\\\"\", \"'''\"]\n---\nDoc comments MUST match contracts.",
                &ParseCanonOptions::with_source_ref(".canons/doc-comments.canon.md"),
            )
            .with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: [prose, data]\n---\nDocs and config MUST stay tidy.",
                &ParseCanonOptions::with_source_ref(".canons/prose-data.canon.md"),
            )
    }

    #[test]
    fn test_file_type_discover_parity_across_languages_and_shebangs() {
        let ws = build_parity_workspace();
        let targets: Vec<String> = [
            "scripts/deploy",
            "bin/custom",
            "notes",
            "pkg/api.go",
            "app/main.py",
            "src/lib.rs",
            "web/app.ts",
            "README.md",
            "ci.yaml",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        let disc = execute_discover(
            &DiscoverOptions {
                include_standard_canons: false,
                ..DiscoverOptions::default()
            },
            Caseload::new().with_intake(CaseloadIntake {
                target_paths: targets,
                ..CaseloadIntake::default()
            }),
            &ws,
        )
        .expect("discover")
        .discovery
        .expect("discovery");

        assert_eq!(
            disc.triggers_join.get(".canons/prog-only.canon.md"),
            Some(&vec![
                "app/main.py".to_string(),
                "bin/custom".to_string(),
                "pkg/api.go".to_string(),
                "scripts/deploy".to_string(),
                "src/lib.rs".to_string(),
                "web/app.ts".to_string(),
            ])
        );
        assert_eq!(
            disc.triggers_join.get(".canons/static-only.canon.md"),
            Some(&vec![
                "pkg/api.go".to_string(),
                "src/lib.rs".to_string(),
                "web/app.ts".to_string(),
            ])
        );
        assert_eq!(
            disc.triggers_join.get(".canons/shell-only.canon.md"),
            Some(&vec!["scripts/deploy".to_string()])
        );
        assert_eq!(
            disc.triggers_join.get(".canons/doc-comments.canon.md"),
            Some(&vec![
                "app/main.py".to_string(),
                "pkg/api.go".to_string(),
                "src/lib.rs".to_string(),
            ])
        );
        assert_eq!(
            disc.triggers_join.get(".canons/prose-data.canon.md"),
            Some(&vec!["README.md".to_string(), "ci.yaml".to_string()])
        );
    }

    #[test]
    fn test_ci_config_discover_integration() {
        let ws = WorkspaceSnapshot::new()
            .with_file_content(".github/workflows/ci.yml", "name: ci\n")
            .with_file_content(".github/actions/setup/action.yaml", "name: setup\n")
            .with_file_content(".gitlab-ci.yml", "stages: [test]\n")
            .with_file_content(".circleci/config.yml", "version: 2.1\n")
            .with_file_content("azure-pipelines.yml", "trigger: [main]\n")
            .with_file_content("Jenkinsfile", "pipeline {}\n")
            .with_file_content(".buildkite/pipeline-release.yml", "steps: []\n")
            .with_file_content("bitbucket-pipelines.yml", "pipelines: {}\n")
            .with_file_content(".woodpecker/lint.yaml", "steps: {}\n")
            .with_file_content(".woodpecker.yml", "steps: {}\n")
            .with_file_content(".drone.yml", "kind: pipeline\n")
            .with_file_content(".travis.yml", "language: rust\n")
            .with_file_content(".github/dependabot.yml", "version: 2\n")
            .with_file_content(".github/scripts/helper.py", "print('hi')\n")
            .with_file_content("scripts/check.sh", "#!/usr/bin/env bash\nset -euo pipefail\n")
            .with_file_content("Makefile", "all:\n\techo ok\n")
            .with_file_content("Cargo.toml", "[package]\nname = \"demo\"\n")
            .with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: ci-config\n---\nCI configs MUST pin actions.",
                &ParseCanonOptions::with_source_ref(".canons/ci-only.canon.md"),
            )
            .with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: yaml\n---\nYAML files MUST be valid.",
                &ParseCanonOptions::with_source_ref(".canons/yaml-only.canon.md"),
            );

        let targets: Vec<String> = [
            ".github/workflows/ci.yml",
            ".github/actions/setup/action.yaml",
            ".gitlab-ci.yml",
            ".circleci/config.yml",
            "azure-pipelines.yml",
            "Jenkinsfile",
            ".buildkite/pipeline-release.yml",
            "bitbucket-pipelines.yml",
            ".woodpecker/lint.yaml",
            ".woodpecker.yml",
            ".drone.yml",
            ".travis.yml",
            ".github/dependabot.yml",
            ".github/scripts/helper.py",
            "scripts/check.sh",
            "Makefile",
            "Cargo.toml",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        let disc = execute_discover(
            &DiscoverOptions {
                include_standard_canons: false,
                ..DiscoverOptions::default()
            },
            Caseload::new().with_intake(CaseloadIntake {
                target_paths: targets,
                ..CaseloadIntake::default()
            }),
            &ws,
        )
        .expect("discover")
        .discovery
        .expect("discovery");

        assert_eq!(
            disc.triggers_join.get(".canons/ci-only.canon.md"),
            Some(&vec![
                ".buildkite/pipeline-release.yml".to_string(),
                ".circleci/config.yml".to_string(),
                ".drone.yml".to_string(),
                ".github/actions/setup/action.yaml".to_string(),
                ".github/workflows/ci.yml".to_string(),
                ".gitlab-ci.yml".to_string(),
                ".travis.yml".to_string(),
                ".woodpecker.yml".to_string(),
                ".woodpecker/lint.yaml".to_string(),
                "Jenkinsfile".to_string(),
                "azure-pipelines.yml".to_string(),
                "bitbucket-pipelines.yml".to_string(),
            ])
        );

        let yaml_hits = disc
            .triggers_join
            .get(".canons/yaml-only.canon.md")
            .expect("yaml hits");
        assert!(yaml_hits.contains(&".github/workflows/ci.yml".to_string()));
        assert!(yaml_hits.contains(&".github/dependabot.yml".to_string()));
        assert!(!yaml_hits.contains(&"Jenkinsfile".to_string()));
    }

    #[test]
    fn test_test_code_discover_across_ecosystems_and_large_rust_inline_tests() {
        let large_inline_rs = format!(
            "{}\n#[cfg(test)]\nmod tests {{\n    #[test]\n    fn works() {{}}\n}}\n",
            "// production line\n".repeat(600)
        );
        let ws = WorkspaceSnapshot::new()
            .with_file_content("web/app.test.ts", "test('ok', () => {});\n")
            .with_file_content("pkg/api_test.go", "package pkg\n")
            .with_file_content("tests/integration/cli.rs", "fn helper() {}\n")
            .with_file_content("src/large_inline.rs", &large_inline_rs)
            .with_file_content("src/prod_only.rs", "pub fn f() {}\n")
            .with_file_content("tests/README.md", "# Test docs\n")
            .with_file_content("tests/fixtures/sample.rs", "pub fn fixture() {}\n")
            .with_file_content("tests/data.json", "{}\n")
            .with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: test-code\n---\nTests MUST remain hermetic.",
                &ParseCanonOptions::with_source_ref(".canons/test-only.canon.md"),
            );

        let targets: Vec<String> = [
            "web/app.test.ts",
            "pkg/api_test.go",
            "tests/integration/cli.rs",
            "src/large_inline.rs",
            "src/prod_only.rs",
            "tests/README.md",
            "tests/fixtures/sample.rs",
            "tests/data.json",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        let result = execute_discover(
            &DiscoverOptions {
                include_standard_canons: false,
                ..DiscoverOptions::default()
            },
            Caseload::new().with_intake(CaseloadIntake {
                target_paths: targets,
                ..CaseloadIntake::default()
            }),
            &ws,
        );
        assert!(result.is_ok(), "discover failed: {result:?}");
        if let Ok(out) = result {
            let matched = out
                .discovery
                .as_ref()
                .and_then(|d| d.triggers_join.get(".canons/test-only.canon.md"));
            assert_eq!(
                matched,
                Some(&vec![
                    "pkg/api_test.go".to_string(),
                    "src/large_inline.rs".to_string(),
                    "tests/integration/cli.rs".to_string(),
                    "web/app.test.ts".to_string(),
                ])
            );
        }
    }
}

mod validate_lints {
    use canon_clerk::canon::ParseCanonOptions;
    use canon_clerk::validate::lint_canon_source;

    #[test]
    fn test_ci_config_validate_alias_and_occlusion() {
        let opts = ParseCanonOptions::with_source_ref(".canons/ci-alias-must-fail.canon.md");
        let alias_diags = lint_canon_source(
            "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: ci\n---\nCI configs MUST be strict.\n",
            &opts,
        )
        .diagnostics;
        assert_eq!(alias_diags.len(), 1);
        assert!(alias_diags[0].message.contains("Did you mean 'ci-config'?"));

        for retired in ["text", "binary"] {
            let retired_diags = lint_canon_source(
                &format!(
                    "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: {retired}\n---\nFiles MUST be clean.\n"
                ),
                &opts,
            )
            .diagnostics;
            assert_eq!(retired_diags.len(), 1);
            assert!(
                retired_diags[0]
                    .message
                    .contains(&format!("Use 'content-class: {retired}'")),
                "unexpected diagnostic: {}",
                retired_diags[0].message
            );
        }

        let occluded_programming = lint_canon_source(
            "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: programming\n  - allow: all\n    file-type: rust\n---\nProgramming files MUST be clean.\n",
            &opts,
        )
        .diagnostics;
        assert_eq!(
            occluded_programming
                .iter()
                .filter_map(|d| d.title.as_deref())
                .collect::<Vec<_>>(),
            vec!["no-subsumed-globs"]
        );

        let occluded_literal = lint_canon_source(
            "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: ci-config\n  - allow: \".gitlab-ci.yml\"\n---\nCI configs MUST be clean.\n",
            &opts,
        )
        .diagnostics;
        assert_eq!(
            occluded_literal
                .iter()
                .filter_map(|d| d.title.as_deref())
                .collect::<Vec<_>>(),
            vec!["no-subsumed-globs"]
        );

        for alias in ["test", "tests", "test-file", "test-source"] {
            let tc_diags = lint_canon_source(
                &format!(
                    "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: {alias}\n---\nTests MUST be hermetic.\n"
                ),
                &opts,
            )
            .diagnostics;
            assert_eq!(tc_diags.len(), 1);
            assert!(
                tc_diags[0].message.contains("Did you mean 'test-code'?"),
                "unexpected diagnostic for alias `{alias}`: {}",
                tc_diags[0].message
            );
        }
    }
}
