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
            include_builtins: false,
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
