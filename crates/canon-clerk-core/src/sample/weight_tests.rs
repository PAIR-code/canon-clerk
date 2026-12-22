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

#![allow(clippy::expect_used, reason = "unit tests")]

use super::*;
use crate::caseload::SampleStrategy;
use crate::census::{CensusOptions, execute_census_on_disk};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

fn write_fixture(root: &Path, rel: &str, bytes: &[u8]) {
    let full = root.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).expect("create fixture parent dir");
    }
    fs::write(&full, bytes).expect("write fixture file");
}

fn census_dir(root: &Path) -> Caseload {
    execute_census_on_disk(&Caseload::new(), root, &CensusOptions::default())
        .expect("census succeeds")
}

mod equal_splits_and_strategies {
    use super::*;

    #[test]
    fn unary_chains_preserve_weight_and_sibling_files_bucket_against_subdirs() {
        let temp = TempDir::new().expect("tempdir");
        let root = temp.path();

        for name in ["a.md", "b.md", "c.md", "d.md"] {
            write_fixture(root, name, b"root doc\n");
        }
        write_fixture(root, "java/com/acme/App.java", b"class App {}\n");
        for i in 0..10 {
            write_fixture(root, &format!("fixtures/f{i:02}.json"), b"{}\n");
        }

        let caseload = census_dir(root);
        let opts = SampleOptions {
            strategy: SampleStrategy::EqualSplits,
            ..SampleOptions::default()
        };
        let sampled = execute_sample_on_disk(&caseload, root, &opts)
            .expect("sample succeeds")
            .sample
            .expect("sample populated");

        let weights: BTreeMap<&str, f64> = sampled
            .entries
            .iter()
            .map(|e| (e.path.as_str(), e.weight))
            .collect();

        let eps = 1e-12;
        assert!((weights["java/com/acme/App.java"] - (1.0 / 3.0)).abs() < eps);
        assert!((weights["a.md"] - (1.0 / 12.0)).abs() < eps);
        assert!((weights["fixtures/f00.json"] - (1.0 / 30.0)).abs() < eps);

        let sum: f64 = sampled.entries.iter().map(|e| e.weight).sum();
        assert!(
            (sum - 1.0).abs() < 1e-9,
            "weights should sum to 1.0, got {sum}"
        );
    }

    #[test]
    fn nested_sibling_files_bucket_alongside_nested_subdirectories() {
        let temp = TempDir::new().expect("tempdir");
        let root = temp.path();

        write_fixture(root, "src/lib.rs", b"pub fn lib() {}\n");
        write_fixture(root, "src/main.rs", b"fn main() {}\n");
        write_fixture(root, "src/sub/mod.rs", b"pub fn sub() {}\n");

        let caseload = census_dir(root);
        let opts = SampleOptions {
            strategy: SampleStrategy::EqualSplits,
            ..SampleOptions::default()
        };
        let sampled = execute_sample_on_disk(&caseload, root, &opts)
            .expect("sample succeeds")
            .sample
            .expect("sample populated");

        let weights: BTreeMap<&str, f64> = sampled
            .entries
            .iter()
            .map(|e| (e.path.as_str(), e.weight))
            .collect();

        let eps = 1e-12;
        assert!((weights["src/sub/mod.rs"] - 0.5).abs() < eps);
        assert!((weights["src/lib.rs"] - 0.25).abs() < eps);
        assert!((weights["src/main.rs"] - 0.25).abs() < eps);
    }

    #[test]
    fn uniform_size_weighted_and_blended_strategies_produce_expected_normalized_weights() {
        let temp = TempDir::new().expect("tempdir");
        let root = temp.path();

        write_fixture(root, "tiny.txt", b"ab");
        write_fixture(root, "sub/large.rs", &"x".repeat(200).into_bytes());
        write_fixture(root, "sub/medium.rs", &"y".repeat(98).into_bytes());

        let caseload = census_dir(root);

        let uniform = execute_sample_on_disk(
            &caseload,
            root,
            &SampleOptions {
                strategy: SampleStrategy::Uniform,
                ..SampleOptions::default()
            },
        )
        .expect("uniform")
        .sample
        .expect("sample");
        let eps = 1e-12;
        for entry in &uniform.entries {
            assert!((entry.weight - (1.0 / 3.0)).abs() < eps);
        }

        let size_weighted = execute_sample_on_disk(
            &caseload,
            root,
            &SampleOptions {
                strategy: SampleStrategy::SizeWeighted,
                ..SampleOptions::default()
            },
        )
        .expect("size_weighted")
        .sample
        .expect("sample");
        let p_weights: BTreeMap<&str, f64> = size_weighted
            .entries
            .iter()
            .map(|e| (e.path.as_str(), e.weight))
            .collect();
        assert!((p_weights["sub/large.rs"] - (200.0 / 300.0)).abs() < eps);
        assert!((p_weights["sub/medium.rs"] - (98.0 / 300.0)).abs() < eps);
        assert!((p_weights["tiny.txt"] - (2.0 / 300.0)).abs() < eps);

        let equal_splits = execute_sample_on_disk(
            &caseload,
            root,
            &SampleOptions {
                strategy: SampleStrategy::EqualSplits,
                ..SampleOptions::default()
            },
        )
        .expect("equal_splits")
        .sample
        .expect("sample");
        let s_weights: BTreeMap<&str, f64> = equal_splits
            .entries
            .iter()
            .map(|e| (e.path.as_str(), e.weight))
            .collect();

        let blended = execute_sample_on_disk(&caseload, root, &SampleOptions::default())
            .expect("blended")
            .sample
            .expect("sample");
        assert_eq!(blended.strategy, SampleStrategy::Blended);
        for entry in &blended.entries {
            let expected =
                (s_weights[entry.path.as_str()] + (1.0 / 3.0) + p_weights[entry.path.as_str()])
                    / 3.0;
            assert!((entry.weight - expected).abs() < eps);
        }
    }
}
