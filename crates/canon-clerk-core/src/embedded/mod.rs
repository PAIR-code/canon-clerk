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

//! Compile-time embedded `standard:<domain>/<stem>` and `extended:<domain>/<stem>` canon registries (`SPEC.md` §3.1).

/// A single curated standard or extended canon embedded into the binary at compile time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmbeddedCanon {
    /// Canonical source-qualified reference (`standard:<domain>/<stem>` or `extended:<domain>/<stem>`, without `.canon.md`).
    pub source_ref: &'static str,
    /// Domain pack directory name (e.g. `"cli"`, `"canon-authoring"`, `"readme-authoring"`).
    pub domain: &'static str,
    /// Canon file stem without `.canon.md` extension.
    pub stem: &'static str,
    /// Raw UTF-8 Markdown source embedded via `include_str!`.
    pub raw_markdown: &'static str,
}

include!(concat!(env!("OUT_DIR"), "/embedded_generated.rs"));

/// Returns all embedded `standard:*` canons in deterministic lexicographical order by `source_ref`.
pub fn standard_canons() -> &'static [EmbeddedCanon] {
    STANDARD_CANONS
}

/// Looks up an embedded standard canon by its canonical `standard:<domain>/<stem>` reference.
pub fn find_standard_canon(source_ref: &str) -> Option<&'static EmbeddedCanon> {
    STANDARD_CANONS
        .binary_search_by_key(&source_ref, |entry| entry.source_ref)
        .ok()
        .map(|idx| &STANDARD_CANONS[idx])
}

/// Returns all embedded opt-in `extended:*` canons in deterministic lexicographical order by `source_ref`.
pub fn extended_canons() -> &'static [EmbeddedCanon] {
    EXTENDED_CANONS
}

/// Looks up an embedded opt-in extended canon by its canonical `extended:<domain>/<stem>` reference.
pub fn find_extended_canon(source_ref: &str) -> Option<&'static EmbeddedCanon> {
    EXTENDED_CANONS
        .binary_search_by_key(&source_ref, |entry| entry.source_ref)
        .ok()
        .map(|idx| &EXTENDED_CANONS[idx])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canon::{CanonSourceKind, ParseCanonOptions, parse_canon};
    use crate::caseload::{Caseload, CaseloadDiscovery, DiscoveryMode};
    use crate::discover::WorkspaceSnapshot;
    use crate::validate::{ValidateOptions, execute_validate};
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::Path;

    #[test]
    fn test_standard_registry_is_non_empty_sorted_and_lookupable() {
        let standard = standard_canons();
        assert!(!standard.is_empty(), "embedded standard corpus must exist");

        for pair in standard.windows(2) {
            assert!(
                pair[0].source_ref < pair[1].source_ref,
                "standard registry must be strictly sorted: {} >= {}",
                pair[0].source_ref,
                pair[1].source_ref
            );
        }

        for entry in standard {
            assert_eq!(
                entry.source_ref,
                format!("standard:{}/{}", entry.domain, entry.stem)
            );
            assert!(!entry.source_ref.ends_with(".canon.md"));
            assert!(!entry.source_ref.ends_with(".md"));
            assert!(!entry.raw_markdown.trim().is_empty());
            assert_eq!(find_standard_canon(entry.source_ref), Some(entry));
        }

        assert_eq!(find_standard_canon("standard:nonexistent/rule"), None);
    }

    #[test]
    fn test_standard_registry_matches_canons_standard_directory_on_disk() {
        let standard_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join("canons")
            .join("standard");
        let mut disk_refs = BTreeSet::new();

        for domain_entry in fs::read_dir(&standard_root).expect("read canons/standard/") {
            let domain_entry = domain_entry.expect("domain dir entry");
            let domain_path = domain_entry.path();
            if !domain_path.is_dir() {
                continue;
            }
            let domain = domain_entry.file_name().to_string_lossy().into_owned();
            for file_entry in fs::read_dir(&domain_path).expect("read domain dir") {
                let file_entry = file_entry.expect("file entry");
                let file_path = file_entry.path();
                if !file_path.is_file() {
                    continue;
                }
                let name = file_entry.file_name().to_string_lossy().into_owned();
                if let Some(stem) = name.strip_suffix(".canon.md") {
                    disk_refs.insert(format!("standard:{domain}/{stem}"));
                }
            }
        }

        let embedded_refs: BTreeSet<String> = standard_canons()
            .iter()
            .map(|entry| entry.source_ref.to_string())
            .collect();
        assert_eq!(embedded_refs, disk_refs);
    }

    #[test]
    fn test_all_embedded_standard_canons_parse_and_validate_with_zero_errors_and_zero_warnings() {
        let mut snapshot = WorkspaceSnapshot::new().with_standard();
        let mut candidate_canons = Vec::new();

        for entry in standard_canons() {
            let opts = ParseCanonOptions::with_source_ref(entry.source_ref);
            let parsed = parse_canon(entry.raw_markdown, &opts)
                .unwrap_or_else(|err| panic!("failed to parse {}: {err}", entry.source_ref));
            assert_eq!(parsed.source_kind, Some(CanonSourceKind::Standard));
            assert_eq!(parsed.source_ref.as_deref(), Some(entry.source_ref));
            assert_eq!(parsed.file_path, None);
            candidate_canons.push(entry.source_ref.to_string());
        }

        assert!(
            snapshot.existing_files.is_empty(),
            "with_standard() must not populate existing_files"
        );
        assert_eq!(snapshot.canons.len(), standard_canons().len());

        let caseload = Caseload::new().with_discovery(CaseloadDiscovery {
            mode: DiscoveryMode::AllCanons,
            candidate_canons,
            ..CaseloadDiscovery::default()
        });

        let validated = execute_validate(
            &ValidateOptions {
                max_warnings: Some(0),
            },
            caseload,
            &snapshot,
        )
        .expect("validate embedded standard canons");

        let validation = validated.validation.expect("validation populated");
        let mut failures = Vec::new();
        for (canon_ref, meta) in &validation.results {
            if meta.error_count > 0 || meta.warning_count > 0 {
                failures.push(format!(
                    "{canon_ref}: {} errors, {} warnings: {:?}",
                    meta.error_count, meta.warning_count, meta.diagnostics
                ));
            }
        }
        assert!(
            failures.is_empty() && !validation.has_errors,
            "embedded standard canons must pass validate with 0 errors and 0 warnings:\n{}",
            failures.join("\n")
        );
        // Keep snapshot mutable reference used cleanly
        snapshot.existing_files.clear();
    }

    mod extended_registry {
        use super::*;

        #[test]
        fn test_extended_registry_is_non_empty_sorted_lookupable_and_disjoint_from_standard() {
            let extended = extended_canons();
            assert!(!extended.is_empty(), "embedded extended corpus must exist");

            for pair in extended.windows(2) {
                assert!(
                    pair[0].source_ref < pair[1].source_ref,
                    "extended registry must be strictly sorted: {} >= {}",
                    pair[0].source_ref,
                    pair[1].source_ref
                );
            }

            let standard_domains: BTreeSet<&str> =
                standard_canons().iter().map(|e| e.domain).collect();
            let mut extended_domains = BTreeSet::new();
            for entry in extended {
                assert_eq!(
                    entry.source_ref,
                    format!("extended:{}/{}", entry.domain, entry.stem)
                );
                assert!(!entry.source_ref.ends_with(".canon.md"));
                assert!(!entry.raw_markdown.trim().is_empty());
                assert_eq!(find_extended_canon(entry.source_ref), Some(entry));
                extended_domains.insert(entry.domain);
            }

            let overlap: Vec<&str> = standard_domains
                .intersection(&extended_domains)
                .copied()
                .collect();
            assert!(
                overlap.is_empty(),
                "canons/standard/ and canons/extended/ domains must be strictly disjoint; overlapping domains: {overlap:?}"
            );
            assert_eq!(find_extended_canon("extended:nonexistent/rule"), None);
        }

        #[test]
        fn test_extended_registry_matches_canons_extended_directory_on_disk() {
            let extended_root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join("canons")
                .join("extended");
            let mut disk_refs = BTreeSet::new();
            for domain_entry in fs::read_dir(&extended_root).expect("read canons/extended/") {
                let domain_entry = domain_entry.expect("domain dir entry");
                let domain_path = domain_entry.path();
                if !domain_path.is_dir() {
                    continue;
                }
                let domain = domain_entry.file_name().to_string_lossy().into_owned();
                for file_entry in fs::read_dir(&domain_path).expect("read domain dir") {
                    let file_entry = file_entry.expect("file entry");
                    let file_path = file_entry.path();
                    if !file_path.is_file() {
                        continue;
                    }
                    let name = file_entry.file_name().to_string_lossy().into_owned();
                    if let Some(stem) = name.strip_suffix(".canon.md") {
                        disk_refs.insert(format!("extended:{domain}/{stem}"));
                    }
                }
            }
            let embedded_refs: BTreeSet<String> = extended_canons()
                .iter()
                .map(|entry| entry.source_ref.to_string())
                .collect();
            assert_eq!(embedded_refs, disk_refs);
        }

        #[test]
        fn test_synthetic_extended_canon_parses_with_extended_source_kind_and_isolates_file_tree() {
            let source_ref = "extended:synthetic-pack/example-invariant";
            let raw = "---\ntrigger-policy-chain:\n  - allow: \"**/*.rs\"\ntags:\n  - synthetic-pack\n---\nFunctions MUST return explicit errors.\n\nRationale: Synthetic test fixture for extended realm sourcing.\n";
            let opts = ParseCanonOptions::with_source_ref(source_ref);
            let parsed = parse_canon(raw, &opts).expect("parse synthetic extended canon");
            assert_eq!(parsed.source_kind, Some(CanonSourceKind::Extended));
            assert_eq!(parsed.source_ref.as_deref(), Some(source_ref));
            assert_eq!(parsed.file_path, None);

            let snapshot = WorkspaceSnapshot::new().with_extended();
            assert!(
                snapshot.existing_files.is_empty(),
                "with_extended() must not populate existing_files"
            );
            assert_eq!(snapshot.canons.len(), extended_canons().len());
        }
    }
}
