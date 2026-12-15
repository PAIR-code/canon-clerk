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

//! Integration tests for `match-shebang:` and `content-class:` leaf modifiers in
//! `trigger-policy-chain:` (`SPEC.md` §4.2.3).

mod discover_modifiers {
    use canon_clerk::canon::ParseCanonOptions;
    use canon_clerk::caseload::{Caseload, CaseloadIntake, FileArtifact, FileChangeStatus};
    use canon_clerk::discover::{
        DiscoverOptions, WorkspaceSnapshot, execute_discover, execute_discover_on_disk,
    };
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(prefix: &str) -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("canon-clerk-{prefix}-{}-{n}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create tempdir");
            Self(path)
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn test_match_shebang_with_extensions_versions_wildcard_and_composition() {
        let ws = WorkspaceSnapshot::new()
            .with_file_content("scripts/run", "#!/usr/bin/env python3.12\nimport os\n")
            .with_file_content(
                "scripts/deploy.v2",
                "#!/usr/bin/env -S FOO=1 bash\necho ok\n",
            )
            .with_file_content("bin/tool.cgi", "#!/usr/bin/python3\nprint('hi')\n")
            .with_file_content("bin/custom", "#!/usr/bin/env custom-tool\nrun\n")
            .with_file_content("vendor/ignored", "#!/usr/bin/env python3\nimport os\n")
            .with_file_content("docs/example.txt", "note:\n#!/usr/bin/env python3\n")
            .with_file_content("README.md", "# Plain markdown\n")
            .with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - deny: \"vendor/**\"\n  - allow: all\n    match-shebang: [python, python3]\n---\nPython scripts MUST be clean.",
                &ParseCanonOptions::with_source_ref(".canons/py-shebang.canon.md"),
            )
            .with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - allow: all\n    match-shebang: bash\n---\nBash scripts MUST use strict mode.",
                &ParseCanonOptions::with_source_ref(".canons/bash-shebang.canon.md"),
            )
            .with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - deny: \"vendor/**\"\n  - allow: all\n    match-shebang: \"*\"\n---\nExecutable scripts MUST document usage.",
                &ParseCanonOptions::with_source_ref(".canons/any-shebang.canon.md"),
            )
            .with_canon_markdown(
                "---\ntrigger-policy-chain:\n  - deny: \"vendor/**\"\n  - allow: all\n    match-shebang: python\n    match-str: \"import os\"\n---\nPython scripts importing os MUST handle errors.",
                &ParseCanonOptions::with_source_ref(".canons/py-os-shebang.canon.md"),
            );

        let targets: Vec<String> = [
            "scripts/run",
            "scripts/deploy.v2",
            "bin/tool.cgi",
            "bin/custom",
            "vendor/ignored",
            "docs/example.txt",
            "README.md",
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
            disc.triggers_join.get(".canons/py-shebang.canon.md"),
            Some(&vec!["bin/tool.cgi".to_string(), "scripts/run".to_string(),])
        );
        assert_eq!(
            disc.triggers_join.get(".canons/bash-shebang.canon.md"),
            Some(&vec!["scripts/deploy.v2".to_string()])
        );
        assert_eq!(
            disc.triggers_join.get(".canons/any-shebang.canon.md"),
            Some(&vec![
                "bin/custom".to_string(),
                "bin/tool.cgi".to_string(),
                "scripts/deploy.v2".to_string(),
                "scripts/run".to_string(),
            ])
        );
        assert_eq!(
            disc.triggers_join.get(".canons/py-os-shebang.canon.md"),
            Some(&vec!["scripts/run".to_string()])
        );
    }

    #[test]
    fn test_content_class_text_and_binary_from_disk_and_deleted_fail_closed() {
        let dir = TempDirGuard::new("leaf-modifiers");
        fs::create_dir_all(dir.0.join(".canons")).expect("mkdir .canons");
        fs::create_dir_all(dir.0.join("bin")).expect("mkdir bin");
        fs::create_dir_all(dir.0.join("src")).expect("mkdir src");
        fs::write(dir.0.join("src/app.txt"), b"hello world\n").expect("write text");
        fs::write(dir.0.join("src/empty.dat"), b"").expect("write empty");
        fs::write(dir.0.join("bin/elf"), b"\x7fELF\x00\x01\x02").expect("write elf");
        fs::write(dir.0.join("bin/badutf8.raw"), [0xff, 0xfe, 0x41]).expect("write raw");
        fs::write(dir.0.join("bin/shebang_nul"), b"#!/bin/sh\n\x00\x01").expect("write nul");
        fs::write(
            dir.0.join(".canons/text-only.canon.md"),
            "---\ntrigger-policy-chain:\n  - allow: all\n    content-class: text\n---\nText files MUST stay clean.\n",
        )
        .expect("write text canon");
        fs::write(
            dir.0.join(".canons/binary-only.canon.md"),
            "---\ntrigger-policy-chain:\n  - allow: all\n    content-class: binary\n---\nBinary files MUST be tracked via LFS.\n",
        )
        .expect("write binary canon");
        fs::write(
            dir.0.join(".canons/shebang-only.canon.md"),
            "---\ntrigger-policy-chain:\n  - allow: all\n    match-shebang: \"*\"\n---\nShebang files MUST be valid UTF-8.\n",
        )
        .expect("write shebang canon");

        let mut diffs = BTreeMap::new();
        diffs.insert(
            "src/deleted.txt".to_string(),
            FileArtifact {
                path: "src/deleted.txt".to_string(),
                status: FileChangeStatus::Deleted,
                previous_path: None,
                lines_added: 0,
                lines_deleted: 3,
                patch: None,
                patch_omission_reason: None,
                content: None,
                content_omission_reason: None,
            },
        );

        let targets: Vec<String> = [
            "src/app.txt",
            "src/empty.dat",
            "bin/elf",
            "bin/badutf8.raw",
            "bin/shebang_nul",
            "src/deleted.txt",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        let disc = execute_discover_on_disk(
            &DiscoverOptions {
                include_builtins: false,
                ..DiscoverOptions::default()
            },
            Caseload::new().with_intake(CaseloadIntake {
                target_paths: targets,
                diffs,
                ..CaseloadIntake::default()
            }),
            &dir.0,
        )
        .expect("discover")
        .discovery
        .expect("discovery");

        assert_eq!(
            disc.triggers_join.get(".canons/text-only.canon.md"),
            Some(&vec![
                "src/app.txt".to_string(),
                "src/empty.dat".to_string(),
            ])
        );
        assert_eq!(
            disc.triggers_join.get(".canons/binary-only.canon.md"),
            Some(&vec![
                "bin/badutf8.raw".to_string(),
                "bin/elf".to_string(),
                "bin/shebang_nul".to_string(),
            ])
        );
        assert!(
            !disc
                .triggers_join
                .contains_key(".canons/shebang-only.canon.md")
        );
    }
}

mod validate_modifiers {
    use canon_clerk::canon::ParseCanonOptions;
    use canon_clerk::validate::lint_canon_source;

    fn lint(raw: &str) -> Vec<(String, String)> {
        let opts = ParseCanonOptions::with_source_ref(".canons/modifier-check.canon.md");
        lint_canon_source(raw, &opts)
            .diagnostics
            .into_iter()
            .map(|d| (d.title.unwrap_or_default(), d.message))
            .collect()
    }

    #[test]
    fn test_invalid_match_shebang_and_content_class_emit_actionable_hints() {
        let empty_shebang =
            lint("---\ntrigger-policy-chain:\n  - allow: all\n    match-shebang: []\n---\nRule.\n");
        assert!(empty_shebang.iter().any(|(t, m)| {
            t == "valid-trigger-policy-chain" && m.contains("match-shebang") && m.contains("empty")
        }));

        let path_shebang = lint(
            "---\ntrigger-policy-chain:\n  - allow: all\n    match-shebang: \"/usr/bin/python\"\n---\nRule.\n",
        );
        assert!(path_shebang.iter().any(|(t, m)| {
            t == "valid-trigger-policy-chain" && m.contains("interpreter basename")
        }));

        let bad_class_case = lint(
            "---\ntrigger-policy-chain:\n  - allow: all\n    content-class: TEXT\n---\nRule.\n",
        );
        assert!(bad_class_case.iter().any(|(t, m)| {
            t == "valid-trigger-policy-chain" && m.contains("Did you mean 'text'?")
        }));

        let bad_class_val = lint(
            "---\ntrigger-policy-chain:\n  - allow: all\n    content-class: utf8\n---\nRule.\n",
        );
        assert!(bad_class_val.iter().any(|(t, m)| {
            t == "valid-trigger-policy-chain" && m.contains("Expected 'text' or 'binary'.")
        }));

        let bad_class_type = lint(
            "---\ntrigger-policy-chain:\n  - allow: all\n    content-class: [text]\n---\nRule.\n",
        );
        assert!(bad_class_type.iter().any(|(t, m)| {
            t == "valid-trigger-policy-chain" && m.contains("must be a string ('text' or 'binary')")
        }));
    }

    #[test]
    fn test_qualified_catch_all_and_occlusion_rules() {
        // Qualified catch-all with match-shebang or content-class is NOT redundant.
        assert!(
            lint(
                "---\ntrigger-policy-chain:\n  - allow: all\n    content-class: text\n---\nCode MUST stay clean.\n"
            )
            .is_empty()
        );
        assert!(
            lint(
                "---\ntrigger-policy-chain:\n  - allow: all\n    match-shebang: \"*\"\n---\nCode MUST stay clean.\n"
            )
            .is_empty()
        );

        // content-class: text occludes match-shebang and match-str (both require readable UTF-8 text).
        let text_occludes_shebang = lint(
            "---\ntrigger-policy-chain:\n  - allow: all\n    content-class: text\n  - allow: all\n    match-shebang: python\n---\nCode MUST stay clean.\n",
        );
        assert_eq!(
            text_occludes_shebang
                .iter()
                .map(|(t, _)| t.as_str())
                .collect::<Vec<_>>(),
            vec!["no-subsumed-globs"]
        );

        // Soundness: content-class: text does NOT occlude static file-type: rust (e.g. deleted/binary .rs).
        assert!(
            lint("---\ntrigger-policy-chain:\n  - allow: all\n    content-class: text\n  - allow: all\n    file-type: rust\n---\nCode MUST stay clean.\n")
                .is_empty()
        );

        // match-shebang: "*" occludes match-shebang: python, and python occludes python3.
        let star_occludes = lint(
            "---\ntrigger-policy-chain:\n  - allow: all\n    match-shebang: \"*\"\n  - allow: all\n    match-shebang: python\n---\nCode MUST stay clean.\n",
        );
        assert_eq!(
            star_occludes
                .iter()
                .map(|(t, _)| t.as_str())
                .collect::<Vec<_>>(),
            vec!["no-subsumed-globs"]
        );

        // Union occlusion: text + binary covers any rule requiring readable head bytes.
        let union_class = lint(
            "---\ntrigger-policy-chain:\n  - allow: all\n    content-class: text\n  - deny: all\n    content-class: binary\n  - allow: all\n    match-shebang: bash\n---\nCode MUST stay clean.\n",
        );
        assert_eq!(
            union_class
                .iter()
                .map(|(t, _)| t.as_str())
                .collect::<Vec<_>>(),
            vec!["no-subsumed-globs"]
        );

        // Union occlusion: multiple match-shebang rules combining to cover a later list.
        let union_shebang = lint(
            "---\ntrigger-policy-chain:\n  - allow: all\n    match-shebang: python\n  - allow: all\n    match-shebang: bash\n  - allow: all\n    match-shebang: [python3, bash]\n---\nCode MUST stay clean.\n",
        );
        assert_eq!(
            union_shebang
                .iter()
                .map(|(t, _)| t.as_str())
                .collect::<Vec<_>>(),
            vec!["no-subsumed-globs"]
        );

        // Union occlusion: multiple file-type rules combining to cover a later list.
        let union_file_type = lint(
            "---\ntrigger-policy-chain:\n  - allow: all\n    file-type: [python, rust]\n  - allow: all\n    file-type: go\n  - allow: all\n    file-type: [python, go]\n---\nCode MUST stay clean.\n",
        );
        assert_eq!(
            union_file_type
                .iter()
                .map(|(t, _)| t.as_str())
                .collect::<Vec<_>>(),
            vec!["no-subsumed-globs"]
        );
    }
}
