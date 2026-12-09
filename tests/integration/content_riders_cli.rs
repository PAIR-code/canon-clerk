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

use crate::common::{self, bin_path};
use canon_clerk::Caseload;
use std::fs;
use std::process::Command;

#[test]
fn test_cli_live_disk_discover_and_audit_match_identical_content_rider_canons() {
    let ws = common::TempCanonWorkspace::new("content-riders-parity");
    let root = ws.path();

    fs::write(
        root.join(".canons/rust-tests-only.canon.md"),
        "\
---
trigger-policy-chain:
  - allow: \"**/*.rs\"
    match-str: [\"#[cfg(test)]\", \"#[test]\"]
inspect:
  - diff
---
Rust unit tests MUST remain deterministic.
",
    )
    .expect("write match-str canon");

    fs::write(
        root.join(".canons/shebang-scripts.canon.md"),
        "\
---
trigger-policy-chain:
  - allow: all
    match-regex: \"^#!/.*\\\\b(?:ba)?sh\\\\b\"
inspect:
  - diff
---
Shell scripts MUST set strict error handling.
",
    )
    .expect("write match-regex canon");

    fs::create_dir_all(root.join("scripts")).expect("create scripts dir");
    fs::write(
        root.join("src/with_tests.rs"),
        "pub fn ok() {}\n\n#[cfg(test)]\nmod tests {}\n",
    )
    .expect("write rust test file");
    fs::write(
        root.join("src/prod_only.rs"),
        "pub fn add(a: i32, b: i32) -> i32 { a + b }\n",
    )
    .expect("write rust prod file");
    fs::write(root.join("scripts/helper"), "#!/bin/sh\necho ok\n").expect("write shell script");

    let diff_path = root.join("changes.diff");
    fs::write(
        &diff_path,
        "\
diff --git a/src/with_tests.rs b/src/with_tests.rs
--- a/src/with_tests.rs
+++ b/src/with_tests.rs
@@ -1 +1 @@
-pub fn ok() {}
+pub fn ok() { /* updated */ }
diff --git a/src/prod_only.rs b/src/prod_only.rs
--- a/src/prod_only.rs
+++ b/src/prod_only.rs
@@ -1 +1 @@
-pub fn add(a: i32, b: i32) -> i32 { a + b }
+pub fn add(a: i32, b: i32) -> i32 { a.saturating_add(b) }
diff --git a/scripts/helper b/scripts/helper
--- a/scripts/helper
+++ b/scripts/helper
@@ -1,2 +1,2 @@
 #!/bin/sh
-echo old
+echo ok
",
    )
    .expect("write diff file");

    let run_stage = |args: &[&str]| -> Caseload {
        let out = Command::new(bin_path())
            .current_dir(root)
            .args(args)
            .env_remove("GEMINI_API_KEY")
            .env_remove("TYPESAFE_API_KEY")
            .env_remove("GITHUB_ACTIONS")
            .env("HOME", "/nonexistent-canon-clerk-home")
            .env("XDG_CONFIG_HOME", "/nonexistent-canon-clerk-xdg-dir")
            .output()
            .expect("execute canon-clerk binary");
        assert_eq!(
            out.status.code(),
            Some(0),
            "command {args:?} failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("parse Caseload JSON")
    };

    let diff_arg = diff_path.to_str().expect("utf8 diff path");
    let discover_caseload = run_stage(&[
        "discover",
        "--no-builtins",
        "--canon",
        ".canons/rust-tests-only.canon.md",
        "--canon",
        ".canons/shebang-scripts.canon.md",
        "--diff",
        diff_arg,
        "--json",
    ]);
    let audit_caseload = run_stage(&[
        "audit",
        "--no-builtins",
        "--canon",
        ".canons/rust-tests-only.canon.md",
        "--canon",
        ".canons/shebang-scripts.canon.md",
        "--diff",
        diff_arg,
        "--on-missing-credentials",
        "skip",
        "--json",
    ]);

    let discover_disc = discover_caseload.discovery.expect("discover .discovery");
    let audit_disc = audit_caseload.discovery.expect("audit .discovery");

    assert_eq!(audit_disc.candidate_canons, discover_disc.candidate_canons);
    assert_eq!(audit_disc.triggers_join, discover_disc.triggers_join);
    assert_eq!(
        audit_disc
            .triggers_join
            .get(".canons/rust-tests-only.canon.md")
            .cloned(),
        Some(vec!["src/with_tests.rs".to_string()])
    );
    assert_eq!(
        audit_disc
            .triggers_join
            .get(".canons/shebang-scripts.canon.md")
            .cloned(),
        Some(vec!["scripts/helper".to_string()])
    );
}
