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
use crate::census::{CensusOptions, execute_census_on_disk};
use std::collections::BTreeMap;
use std::fs;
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

fn nz(v: usize) -> NonZeroUsize {
    NonZeroUsize::new(v).expect("non-zero test bound")
}

mod equal_splits_weighting {
    use super::*;

    #[test]
    fn unary_chains_preserve_weight_and_sibling_files_bucket_against_subdirs() {
        let temp = TempDir::new().expect("tempdir");
        let root = temp.path();

        // Root has 4 direct files (1 virtual bucket = 1/3) and 2 subdirs (`java` = 1/3, `fixtures` = 1/3).
        for name in ["a.md", "b.md", "c.md", "d.md"] {
            write_fixture(root, name, b"root doc\n");
        }
        // Unary chain: `java/com/acme/App.java` receives the entire 1/3 share.
        write_fixture(root, "java/com/acme/App.java", b"class App {}\n");
        // Dense fixture dir: 10 direct files split their 1/3 share -> 1/30 each.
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

        // Only top-level dir `src` (weight 1.0):
        // Inside `src`: direct-file bucket (2 files -> 0.5 / 2 = 0.25 each) + subdir `sub` (0.5).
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

        let prorata = execute_sample_on_disk(
            &caseload,
            root,
            &SampleOptions {
                strategy: SampleStrategy::SizeWeighted,
                ..SampleOptions::default()
            },
        )
        .expect("prorata")
        .sample
        .expect("sample");
        let p_weights: BTreeMap<&str, f64> = prorata
            .entries
            .iter()
            .map(|e| (e.path.as_str(), e.weight))
            .collect();
        assert!((p_weights["sub/large.rs"] - (200.0 / 300.0)).abs() < eps);
        assert!((p_weights["sub/medium.rs"] - (98.0 / 300.0)).abs() < eps);
        assert!((p_weights["tiny.txt"] - (2.0 / 300.0)).abs() < eps);

        let stirpes = execute_sample_on_disk(
            &caseload,
            root,
            &SampleOptions {
                strategy: SampleStrategy::EqualSplits,
                ..SampleOptions::default()
            },
        )
        .expect("stirpes")
        .sample
        .expect("sample");
        let s_weights: BTreeMap<&str, f64> = stirpes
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

mod determinism_and_ranking {
    use super::*;

    #[test]
    fn same_seed_is_bit_for_bit_identical_and_entries_are_path_sorted_with_ranks() {
        let temp = TempDir::new().expect("tempdir");
        let root = temp.path();

        for i in 0..20 {
            write_fixture(root, &format!("src/mod_{i:02}.rs"), b"pub fn x() {}\n");
        }
        let caseload = census_dir(root);
        let opts = SampleOptions {
            max_files: nz(8),
            max_total_chars: nz(10_000),
            seed: "seed-alpha".to_string(),
            ..SampleOptions::default()
        };

        let first = execute_sample_on_disk(&caseload, root, &opts).expect("first sample");
        let second = execute_sample_on_disk(&caseload, root, &opts).expect("second sample");
        assert_eq!(
            serde_json::to_string(&first).expect("json 1"),
            serde_json::to_string(&second).expect("json 2")
        );

        let sample = first.sample.expect("sample populated");
        assert_eq!(sample.stop_reason, SampleStopReason::MaxFiles);
        assert_eq!(sample.sampled_files, 8);

        let paths: Vec<&str> = sample.entries.iter().map(|e| e.path.as_str()).collect();
        let mut sorted = paths.clone();
        sorted.sort_unstable();
        assert_eq!(paths, sorted);

        let mut ranks: Vec<usize> = sample.entries.iter().map(|e| e.rank).collect();
        ranks.sort_unstable();
        assert_eq!(ranks, (1..=8).collect::<Vec<_>>());

        let other = execute_sample_on_disk(
            &caseload,
            root,
            &SampleOptions {
                seed: "seed-beta".to_string(),
                ..opts
            },
        )
        .expect("other seed")
        .sample
        .expect("sample populated");
        let first_ranked: Vec<(&str, usize)> = sample
            .entries
            .iter()
            .map(|e| (e.path.as_str(), e.rank))
            .collect();
        let other_ranked: Vec<(&str, usize)> = other
            .entries
            .iter()
            .map(|e| (e.path.as_str(), e.rank))
            .collect();
        assert_ne!(first_ranked, other_ranked);
    }

    #[test]
    fn relative_order_within_unaffected_subtree_is_stable_under_unrelated_additions() {
        let temp = TempDir::new().expect("tempdir");
        let root = temp.path();

        for i in 0..6 {
            write_fixture(root, &format!("core/f{i}.rs"), b"fn f() {}\n");
        }
        write_fixture(root, "extra/e0.rs", b"fn e() {}\n");

        let equal_opts = SampleOptions {
            strategy: SampleStrategy::EqualSplits,
            ..SampleOptions::default()
        };
        let before = execute_sample_on_disk(&census_dir(root), root, &equal_opts)
            .expect("before")
            .sample
            .expect("sample");
        let order_before: Vec<String> = {
            let mut items: Vec<_> = before
                .entries
                .iter()
                .filter(|e| e.path.starts_with("core/"))
                .collect();
            items.sort_by_key(|e| e.rank);
            items.into_iter().map(|e| e.path.clone()).collect()
        };

        // Add 50 files inside `extra/` (does not change `core/` weights at all).
        for i in 1..=50 {
            write_fixture(root, &format!("extra/e{i}.rs"), b"fn e() {}\n");
        }
        let after = execute_sample_on_disk(&census_dir(root), root, &equal_opts)
            .expect("after")
            .sample
            .expect("sample");
        let order_after: Vec<String> = {
            let mut items: Vec<_> = after
                .entries
                .iter()
                .filter(|e| e.path.starts_with("core/"))
                .collect();
            items.sort_by_key(|e| e.rank);
            items.into_iter().map(|e| e.path.clone()).collect()
        };

        assert_eq!(order_before, order_after);
    }
}

mod budgets_and_backfill {
    use super::*;

    #[test]
    fn skips_oversized_file_and_continues_with_smaller_candidates() {
        let temp = TempDir::new().expect("tempdir");
        let root = temp.path();

        write_fixture(root, "huge/minified.js", &"a".repeat(2_000).into_bytes());
        write_fixture(root, "small/a.rs", b"fn a() {}\n");
        write_fixture(root, "small/b.rs", b"fn b() {}\n");

        let caseload = census_dir(root);
        let opts = SampleOptions {
            max_files: nz(10),
            max_total_chars: nz(100),
            seed: "default".to_string(),
            ..SampleOptions::default()
        };
        let sample = execute_sample_on_disk(&caseload, root, &opts)
            .expect("sample succeeds")
            .sample
            .expect("sample populated");

        assert_eq!(sample.stop_reason, SampleStopReason::MaxTotalChars);
        assert_eq!(sample.sampled_files, 2);
        assert_eq!(sample.skipped_entries.len(), 1);
        assert_eq!(sample.skipped_entries[0].path, "huge/minified.js");
        assert_eq!(
            sample.skipped_entries[0].reason,
            SampleSkipReason::Oversized
        );
    }

    #[test]
    fn stops_cleanly_at_remaining_char_budget_without_marking_normal_files_oversized() {
        let temp = TempDir::new().expect("tempdir");
        let root = temp.path();

        for i in 0..10 {
            write_fixture(
                root,
                &format!("src/f{i:02}.rs"),
                &"x".repeat(40).into_bytes(),
            );
        }

        let caseload = census_dir(root);
        let opts = SampleOptions {
            max_files: nz(50),
            max_total_chars: nz(100),
            seed: "default".to_string(),
            ..SampleOptions::default()
        };
        let sample = execute_sample_on_disk(&caseload, root, &opts)
            .expect("sample succeeds")
            .sample
            .expect("sample populated");

        assert_eq!(sample.stop_reason, SampleStopReason::MaxTotalChars);
        assert_eq!(sample.sampled_files, 2);
        assert_eq!(sample.sampled_chars, 80);
        assert!(
            sample.skipped_entries.is_empty(),
            "normal files not reached due to remaining budget must not be marked oversized"
        );
    }

    #[test]
    fn excludes_binaries_and_preserves_provenance_counts() {
        let temp = TempDir::new().expect("tempdir");
        let root = temp.path();

        write_fixture(root, "src/lib.rs", b"pub fn ok() {}\n");
        write_fixture(root, "assets/logo.png", b"\x89PNG\r\n\x1a\n\x00\x00");

        let caseload = census_dir(root);
        let sample = execute_sample_on_disk(&caseload, root, &SampleOptions::default())
            .expect("sample succeeds")
            .sample
            .expect("sample populated");

        assert_eq!(sample.eligible_text_files, 1);
        assert_eq!(sample.excluded_binary_files, 1);
        assert_eq!(sample.sampled_files, 1);
        assert_eq!(sample.entries[0].path, "src/lib.rs");
        assert_eq!(sample.stop_reason, SampleStopReason::Exhausted);
    }

    #[test]
    fn lazy_read_skips_missing_and_non_utf8_files_and_backfills() {
        let temp = TempDir::new().expect("tempdir");
        let root = temp.path();

        write_fixture(root, "a.rs", b"fn a() {}\n");
        write_fixture(root, "b.rs", b"fn b() {}\n");
        // Known text extension `.txt` containing invalid UTF-8 bytes.
        write_fixture(root, "bad.txt", &[0xff, 0xfe, 0xfd]);
        write_fixture(root, "vanished.rs", b"fn gone() {}\n");

        let caseload = census_dir(root);
        fs::remove_file(root.join("vanished.rs")).expect("remove file after census");

        let opts = SampleOptions {
            max_files: nz(2),
            max_total_chars: nz(10_000),
            seed: "default".to_string(),
            ..SampleOptions::default()
        };
        let sample = execute_sample_on_disk(&caseload, root, &opts)
            .expect("sample succeeds")
            .sample
            .expect("sample populated");

        assert_eq!(sample.sampled_files, 2);
        let sampled_paths: Vec<&str> = sample.entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(sampled_paths, vec!["a.rs", "b.rs"]);

        let skipped: BTreeMap<&str, SampleSkipReason> = sample
            .skipped_entries
            .iter()
            .map(|s| (s.path.as_str(), s.reason))
            .collect();
        assert_eq!(skipped.get("bad.txt"), Some(&SampleSkipReason::NonUtf8));
        assert_eq!(
            skipped.get("vanished.rs"),
            Some(&SampleSkipReason::NotFound)
        );
    }

    #[cfg(unix)]
    #[test]
    fn lazy_read_skips_unreadable_file_with_permission_denied_and_backfills() {
        use std::os::unix::fs::PermissionsExt;

        let temp = TempDir::new().expect("tempdir");
        let root = temp.path();

        write_fixture(root, "a.rs", b"fn a() {}\n");
        write_fixture(root, "secret.rs", b"fn secret() {}\n");

        let caseload = census_dir(root);
        let secret_path = root.join("secret.rs");
        fs::set_permissions(&secret_path, fs::Permissions::from_mode(0o000))
            .expect("chmod 000 secret.rs");

        // Skip assertion if running as root (UID 0 can read mode 000 files).
        let can_still_read = File::open(&secret_path).is_ok();
        let sample = execute_sample_on_disk(&caseload, root, &SampleOptions::default())
            .expect("sample succeeds")
            .sample
            .expect("sample populated");

        fs::set_permissions(&secret_path, fs::Permissions::from_mode(0o644))
            .expect("restore permissions");

        if !can_still_read {
            assert_eq!(sample.sampled_files, 1);
            assert_eq!(sample.entries[0].path, "a.rs");
            assert_eq!(sample.skipped_entries.len(), 1);
            assert_eq!(sample.skipped_entries[0].path, "secret.rs");
            assert_eq!(
                sample.skipped_entries[0].reason,
                SampleSkipReason::PermissionDenied
            );
        }
    }

    #[test]
    fn empty_directory_produces_hydrated_exhausted_sample() {
        let temp = TempDir::new().expect("tempdir");
        let root = temp.path();

        let caseload = census_dir(root);
        let sample = execute_sample_on_disk(&caseload, root, &SampleOptions::default())
            .expect("sample succeeds")
            .sample
            .expect("sample populated");

        assert_eq!(sample.eligible_text_files, 0);
        assert_eq!(sample.sampled_files, 0);
        assert_eq!(sample.stop_reason, SampleStopReason::Exhausted);
        assert!(sample.entries.is_empty());
        assert!(sample.directory_coverage.is_empty());
        assert!(sample.skipped_entries.is_empty());
    }
}

mod option_resolution_and_errors {
    use super::*;

    #[test]
    fn resolves_bounds_and_seed_with_cli_env_default_precedence() {
        assert_eq!(
            resolve_sample_max_files(None, None).expect("default"),
            DEFAULT_SAMPLE_MAX_FILES_NONZERO
        );
        assert_eq!(
            resolve_sample_max_files(None, Some("25")).expect("env"),
            nz(25)
        );
        assert_eq!(
            resolve_sample_max_files(Some(nz(10)), Some("25")).expect("cli wins"),
            nz(10)
        );
        assert!(matches!(
            resolve_sample_max_files(None, Some("0")),
            Err(SampleError::InvalidBound {
                name: ENV_SAMPLE_MAX_FILES,
                ..
            })
        ));

        assert_eq!(
            resolve_sample_max_total_chars(None, None).expect("default"),
            DEFAULT_SAMPLE_MAX_TOTAL_CHARS_NONZERO
        );
        assert_eq!(
            resolve_sample_max_total_chars(None, Some("50000")).expect("env"),
            nz(50_000)
        );
        assert!(matches!(
            resolve_sample_max_total_chars(None, Some("abc")),
            Err(SampleError::InvalidBound {
                name: ENV_SAMPLE_MAX_TOTAL_CHARS,
                ..
            })
        ));

        assert_eq!(
            resolve_sample_seed(None, None).expect("default"),
            DEFAULT_SAMPLE_SEED
        );
        assert_eq!(
            resolve_sample_seed(None, Some("pass-2")).expect("env"),
            "pass-2"
        );
        assert_eq!(
            resolve_sample_seed(Some("cli-seed"), Some("pass-2")).expect("cli wins"),
            "cli-seed"
        );
        assert!(matches!(
            resolve_sample_seed(Some("   "), None),
            Err(SampleError::EmptySeed { .. })
        ));

        assert_eq!(
            resolve_sample_max_file_chars(None, None).expect("default"),
            DEFAULT_SAMPLE_MAX_FILE_CHARS_NONZERO
        );
        assert_eq!(
            resolve_sample_max_file_chars(None, Some("12000")).expect("env"),
            nz(12_000)
        );
        assert!(matches!(
            resolve_sample_max_file_chars(None, Some("0")),
            Err(SampleError::InvalidBound {
                name: ENV_SAMPLE_MAX_FILE_CHARS,
                ..
            })
        ));

        assert_eq!(
            resolve_sample_strategy(None, None).expect("default"),
            SampleStrategy::Blended
        );
        assert_eq!(
            resolve_sample_strategy(None, Some("equal-splits")).expect("kebab env"),
            SampleStrategy::EqualSplits
        );
        assert_eq!(
            resolve_sample_strategy(None, Some("size_weighted")).expect("snake env"),
            SampleStrategy::SizeWeighted
        );
        assert_eq!(
            resolve_sample_strategy(Some(SampleStrategy::Uniform), Some("equal-splits"))
                .expect("cli wins"),
            SampleStrategy::Uniform
        );
        assert!(matches!(
            resolve_sample_strategy(None, Some("bogus")),
            Err(SampleError::InvalidStrategy {
                name: ENV_SAMPLE_STRATEGY,
                ..
            })
        ));
    }

    #[test]
    fn errors_when_census_is_missing_or_root_is_invalid() {
        let temp = TempDir::new().expect("tempdir");
        let missing_census =
            execute_sample_on_disk(&Caseload::new(), temp.path(), &SampleOptions::default());
        assert!(matches!(missing_census, Err(SampleError::MissingCensus)));

        let caseload = census_dir(temp.path());
        let missing_root = execute_sample_on_disk(
            &caseload,
            &temp.path().join("does-not-exist"),
            &SampleOptions::default(),
        );
        assert!(matches!(
            missing_root,
            Err(SampleError::MissingOrUnreadableRoot { .. })
        ));

        let file_path = temp.path().join("not-a-dir.txt");
        fs::write(&file_path, b"hi").expect("write file");
        let not_dir = execute_sample_on_disk(&caseload, &file_path, &SampleOptions::default());
        assert!(matches!(not_dir, Err(SampleError::NotADirectory { .. })));
    }
}
