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

#[test]
fn test_cli_sort_flag_routing_and_usage_exit_codes() {
    // 1. Invalid --sort value exits 2 across scored subcommands
    for stage in ["docket", "admit", "vet", "audit", "apprise"] {
        let out = hermetic_command()
            .args([stage, "--sort", "bogus"])
            .output()
            .expect("run canon-clerk with invalid --sort");
        assert_eq!(
            out.status.code(),
            Some(2),
            "expected exit 2 for `{stage} --sort bogus`"
        );
    }

    // 2. Unscored / single-rubric subcommands reject --sort with exit 2
    for argv in [
        &["survey", "--sort", "score-desc"][..],
        &["classify", "--sort", "score-desc", "test intent"][..],
    ] {
        let out = hermetic_command().args(argv).output().expect("run cli");
        assert_eq!(out.status.code(), Some(2), "expected exit 2 for {argv:?}");
    }
}
