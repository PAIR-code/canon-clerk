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

//! Unified CLI scheduler for static per-track Caseload dependency closures.
//!
//! Pure DAG stage execution lives in `canon-clerk-core` and `canon-clerk-pipeline`.
//! This crate-internal module owns the driving-adapter orchestration layer:
//! - Domain-role feeders (`Filing`, `Environment`, `Survey`; `Inventory` as consumed)
//! - Workspace snapshot materialization and incoming-metadata merging
//! - Statically typed per-track cascade spines (`adjudication`, `advisory`), fast-forward
//!   invalidation, guarded JIT `configure`, and `StageDisposition` watermark derivation.

pub(crate) mod adjudication;
pub(crate) mod advisory;
pub(crate) mod feeders;

use crate::caseload::{Caseload, CaseloadConfig, CaseloadIntake, normalize_commit_messages};
use crate::cli::CliError;
use crate::cli::args::{CanonSelectionArgs, ProviderConfigArgs};
use crate::configure::StoredConfig;
use crate::discover::WorkspaceSnapshot;
use crate::intake::IntakeOptions;
use crate::provider::StructuredModelProvider;
use crate::telemetry::TelemetrySession;
use feeders::map_discover_error;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

/// Execution backend for converged CLI closures (`docket`, `admit`, `dismiss`, `vet`, `audit`, `screen`, `apprise`, `advise`, `classify`).
pub(crate) enum ClosureBackend<'a> {
    /// Reads workspace files from `workspace_root` on disk and constructs live model providers.
    LiveDisk { workspace_root: &'a Path },
    /// Evaluates hermetically in-memory against an injected workspace snapshot and model provider.
    Hermetic {
        workspace: &'a WorkspaceSnapshot,
        provider: &'a dyn StructuredModelProvider,
    },
}

/// Shared execution context passed into scheduler track runners for hermetic env, stored config,
/// backend, and telemetry injection.
pub(crate) struct SchedulerContext<'a> {
    /// Explicit environment variable map (never falls back to ambient `std::env::vars`).
    pub(crate) env: &'a BTreeMap<String, String>,
    /// Pre-loaded host `config.json` (if any), injected for hermetic offline testing.
    pub(crate) stored_config: Option<StoredConfig>,
    /// Disk-backed or hermetic in-memory execution backend.
    pub(crate) backend: &'a ClosureBackend<'a>,
    /// Telemetry session recording per-stage timings and provider usage.
    pub(crate) telemetry: &'a TelemetrySession<'a>,
}

/// Returns `true` if any explicit CLI provider, reasoning, or credential override flag was passed.
pub(crate) fn has_provider_overrides(provider: &ProviderConfigArgs) -> bool {
    provider.provider.is_some()
        || provider.thinking_level.is_some()
        || provider.reasoning_budget.is_some()
        || provider.gemini_api_key.is_some()
        || provider.typesafe_api_key.is_some()
        || provider.local_api_key.is_some()
        || provider.gemini_base_url.is_some()
        || provider.typesafe_base_url.is_some()
        || provider.local_base_url.is_some()
}

/// Returns `true` when an explicit CLI `--provider <slug>` selects a provider different from
/// `existing.provider` (or when no `.config` is present yet). Passing `--provider` matching
/// `.config.provider` is idempotent.
pub(crate) fn is_provider_changed(
    provider_flag: Option<&str>,
    existing: Option<&CaseloadConfig>,
) -> bool {
    let Some(raw) = provider_flag.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    existing.is_none_or(|cfg| cfg.provider.trim() != raw)
}

/// Returns `true` if `opts` specifies any inspectable filing metadata plane override
/// (`pr_title`, `pr_body`, `linked_issues`, or `commit_messages`) that can affect
/// `discover` canon eligibility and therefore requires invalidating `.discovery` and `.validation`.
pub(crate) fn has_filing_metadata_overrides(opts: &IntakeOptions) -> bool {
    opts.pr_title
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
        || opts
            .pr_body
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
        || opts
            .linked_issues
            .as_ref()
            .is_some_and(|issues| !issues.is_empty())
        || opts
            .commit_messages
            .as_ref()
            .is_some_and(|commits| commits.iter().any(|c| !c.message.trim().is_empty()))
}

/// Merges supplementary CLI metadata (`intent`, `pr_title`, `pr_body`, `linked_issues`,
/// `commit_messages`, `workspace_state`) onto an existing [`CaseloadIntake`].
pub(crate) fn merge_metadata_onto_intake(
    mut base: CaseloadIntake,
    opts: &IntakeOptions,
) -> CaseloadIntake {
    if let Some(intent) = opts
        .intent
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        base.intent = Some(intent.to_string());
    }
    if let Some(title) = opts
        .pr_title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        base.pr_title = Some(title.to_string());
    }
    if let Some(body) = opts
        .pr_body
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        base.pr_body = Some(body.to_string());
    }
    if let Some(issues) = opts
        .linked_issues
        .clone()
        .filter(|issues| !issues.is_empty())
    {
        base.linked_issues = Some(issues);
    }
    if let Some(commits) = opts
        .commit_messages
        .clone()
        .and_then(normalize_commit_messages)
    {
        base.commit_messages = Some(commits);
    }
    if let Some(ws_state) = opts.workspace_state {
        base.workspace_state = ws_state;
    }
    base
}

/// Materializes an in-memory [`WorkspaceSnapshot`] from `backend`, backfilling any pre-populated
/// candidate canons (including `inline:*`) referenced in `caseload.discovery` and resolving any
/// explicitly supplied CLI inline canons.
///
/// # Errors
/// Returns [`CliError`] with usage exit code `2` on invalid inline canon syntax, invalid `--canon`
/// globs, or path-escape violations, and runtime exit code `1` on workspace disk I/O errors.
pub(crate) fn materialize_closure_snapshot(
    backend: &ClosureBackend<'_>,
    canons: &CanonSelectionArgs,
    stdin: &mut dyn Read,
    caseload: &Caseload,
) -> Result<(WorkspaceSnapshot, BTreeMap<String, String>), CliError> {
    let inline_canons = canons.resolve_inline_canons(stdin)?;
    let mut snapshot = match backend {
        ClosureBackend::Hermetic { workspace, .. } => (*workspace).clone(),
        ClosureBackend::LiveDisk { workspace_root } => {
            let mut snapshot = WorkspaceSnapshot::from_disk(workspace_root, &canons.canon)
                .map_err(map_discover_error)?;
            if let Some(disc) = &caseload.discovery {
                for canon_ref in &disc.candidate_canons {
                    snapshot.backfill_canon_ref(workspace_root, canon_ref);
                }
            }
            snapshot
        }
    };
    if let Some(disc) = &caseload.discovery {
        snapshot.backfill_inline_canons(&disc.inline_canons);
    }
    for (source_ref, raw_markdown) in &inline_canons {
        snapshot.insert_inline_canon(source_ref.clone(), raw_markdown);
    }
    Ok((snapshot, inline_canons))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caseload::{
        CaseloadDiscovery, CaseloadDocket, CaseloadEvidence, CaseloadValidation, CaseloadVerdict,
        CaseloadVetting, CommitMessageContext, DEFAULT_LOCAL_DISCRIMINATOR_MODEL, HeuristicNode,
        LOCAL_PROVIDER, LinkedIssueContext, ResolvedNodeConfig,
    };
    use crate::cli::provenance::StageDisposition;
    use crate::cli::scheduler::feeders::{
        CascadeDiscoverRequest, resolve_cascade_discover, resolve_cascade_intake,
    };
    use crate::configure::{ConfigureOptions, ConfigureScope, can_fast_forward_existing_config};

    fn sample_linked_issue(number: u64, title: &str) -> LinkedIssueContext {
        LinkedIssueContext {
            number,
            title: Some(title.to_string()),
            author: Some("jimbojw".to_string()),
            labels: vec!["type: fix".to_string()],
            body: Some("Issue details".to_string()),
            url: Some(format!(
                "https://github.com/PAIR-code/canon-clerk/issues/{number}"
            )),
        }
    }

    mod metadata_and_provider_invalidation {
        use super::*;

        #[test]
        fn test_caseload_override_with_commit_messages_merges_and_invalidates_discovery() {
            let incoming = Caseload::new()
                .with_intake(CaseloadIntake {
                    target_paths: vec!["src/lib.rs".to_string()],
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery::default())
                .with_validation(CaseloadValidation::default());

            let intake_opts = IntakeOptions {
                commit_messages: Some(vec![CommitMessageContext {
                    sha: Some("abc1234".to_string()),
                    message: "feat(cli): override commit".to_string(),
                }]),
                ..IntakeOptions::default()
            };

            let result = resolve_cascade_intake(
                "audit",
                &intake_opts,
                Some(incoming),
                &TelemetrySession::noop(),
            )
            .expect("merge commit_messages onto incoming caseload");

            assert_eq!(result.disposition, StageDisposition::Executed);
            assert!(result.intake_changed);
            assert!(result.caseload.discovery.is_none());
            assert!(result.caseload.validation.is_none());
            let intake = result.caseload.intake.expect("intake");
            assert_eq!(intake.target_paths, vec!["src/lib.rs".to_string()]);
            assert_eq!(
                intake.commit_messages.unwrap()[0].message,
                "feat(cli): override commit"
            );
        }

        #[test]
        fn test_caseload_override_with_linked_issues_replaces_and_invalidates_cascade() {
            let incoming = Caseload::new()
                .with_intake(CaseloadIntake {
                    target_paths: vec!["src/lib.rs".to_string()],
                    linked_issues: Some(vec![sample_linked_issue(383, "Original issue")]),
                    ..CaseloadIntake::default()
                })
                .with_discovery(CaseloadDiscovery::default())
                .with_validation(CaseloadValidation::default())
                .with_docket(CaseloadDocket::default())
                .with_evidence(CaseloadEvidence::default())
                .with_vetting(CaseloadVetting::default())
                .with_verdict(CaseloadVerdict::default());

            let intake_opts = IntakeOptions {
                linked_issues: Some(vec![sample_linked_issue(391, "Override issue")]),
                ..IntakeOptions::default()
            };

            let result = resolve_cascade_intake(
                "audit",
                &intake_opts,
                Some(incoming),
                &TelemetrySession::noop(),
            )
            .expect("merge linked_issues onto incoming caseload");

            assert_eq!(result.disposition, StageDisposition::Executed);
            assert!(result.intake_changed);
            assert!(result.caseload.discovery.is_none());
            assert!(result.caseload.validation.is_none());
            assert!(result.caseload.docket.is_none());
            assert!(result.caseload.evidence.is_none());
            assert!(result.caseload.vetting.is_none());
            assert!(result.caseload.verdict.is_none());
            let intake = result.caseload.intake.expect("intake");
            assert_eq!(intake.target_paths, vec!["src/lib.rs".to_string()]);
            let issues = intake.linked_issues.expect("linked_issues");
            assert_eq!(issues.len(), 1);
            assert_eq!(issues[0].number, 391);
            assert_eq!(issues[0].title.as_deref(), Some("Override issue"));
        }

        #[test]
        fn test_empty_linked_issues_does_not_override_or_trigger_metadata_invalidation() {
            let base = CaseloadIntake {
                linked_issues: Some(vec![sample_linked_issue(383, "Original issue")]),
                ..CaseloadIntake::default()
            };
            let opts = IntakeOptions {
                linked_issues: Some(Vec::new()),
                ..IntakeOptions::default()
            };

            assert!(!has_filing_metadata_overrides(&opts));
            let merged = merge_metadata_onto_intake(base, &opts);
            let issues = merged
                .linked_issues
                .expect("existing linked_issues preserved");
            assert_eq!(issues.len(), 1);
            assert_eq!(issues[0].number, 383);
        }

        #[test]
        fn test_matching_provider_flag_is_idempotent_on_pre_populated_caseload() {
            let existing = CaseloadConfig::single_node(
                LOCAL_PROVIDER,
                HeuristicNode::Docket,
                ResolvedNodeConfig::new(DEFAULT_LOCAL_DISCRIMINATOR_MODEL),
            )
            .with_node_model(HeuristicNode::Admit, DEFAULT_LOCAL_DISCRIMINATOR_MODEL)
            .with_node_model(HeuristicNode::Vet, DEFAULT_LOCAL_DISCRIMINATOR_MODEL);

            assert!(!is_provider_changed(None, Some(&existing)));
            assert!(!is_provider_changed(Some("local"), Some(&existing)));
            assert!(!is_provider_changed(Some(" local "), Some(&existing)));
            assert!(is_provider_changed(Some("google"), Some(&existing)));
            assert!(is_provider_changed(Some("local"), None));

            let matching_opts = ConfigureOptions {
                provider: Some("local".to_string()),
                scope: ConfigureScope::closure([HeuristicNode::Vet]),
                ..ConfigureOptions::default()
            };
            assert!(can_fast_forward_existing_config(
                &matching_opts,
                Some(&existing)
            ));

            let differing_opts = ConfigureOptions {
                provider: Some("google".to_string()),
                scope: ConfigureScope::closure([HeuristicNode::Vet]),
                ..ConfigureOptions::default()
            };
            assert!(!can_fast_forward_existing_config(
                &differing_opts,
                Some(&existing)
            ));
        }
    }

    mod snapshot_materialization {
        use super::*;
        use std::fs;
        use std::io::Cursor;

        #[test]
        fn test_live_disk_closure_discover_evaluates_content_riders() {
            let dir = tempfile::Builder::new()
                .prefix("canon-clerk-scheduler-content-riders-")
                .tempdir()
                .expect("create temp workspace");
            let write = |rel: &str, content: &str| {
                let full = dir.path().join(rel);
                if let Some(parent) = full.parent() {
                    fs::create_dir_all(parent).expect("create parent dirs");
                }
                fs::write(full, content).expect("write fixture file");
            };

            write(
                ".canons/rust-tests-only.canon.md",
                "---\ntrigger-policy-chain:\n  - allow: \"**/*.rs\"\n    match-str: [\"#[cfg(test)]\", \"#[test]\"]\ninspect:\n  - diff\n---\nRust unit tests MUST stay deterministic.\n",
            );
            write(
                ".canons/shebang-scripts.canon.md",
                "---\ntrigger-policy-chain:\n  - allow: all\n    match-regex: \"^#!/.*\\\\b(?:ba)?sh\\\\b\"\ninspect:\n  - diff\n---\nShell scripts MUST set strict error handling.\n",
            );
            write(
                "src/with_tests.rs",
                "pub fn ok() {}\n\n#[cfg(test)]\nmod tests {}\n",
            );
            write(
                "src/prod_only.rs",
                "pub fn add(a: i32, b: i32) -> i32 { a + b }\n",
            );
            write("scripts/helper", "#!/bin/sh\necho ok\n");

            let backend = ClosureBackend::LiveDisk {
                workspace_root: dir.path(),
            };
            let canons = CanonSelectionArgs {
                no_standard_canons: true,
                ..CanonSelectionArgs::default()
            };
            let mut intake = CaseloadIntake {
                target_paths: vec![
                    "src/with_tests.rs".to_string(),
                    "src/prod_only.rs".to_string(),
                    "scripts/helper".to_string(),
                ],
                ..CaseloadIntake::default()
            };
            for path in ["src/with_tests.rs", "src/prod_only.rs", "scripts/helper"] {
                intake.diffs.insert(
                    path.to_string(),
                    crate::caseload::FileArtifact {
                        path: path.to_string(),
                        status: crate::caseload::FileChangeStatus::Modified,
                        previous_path: None,
                        lines_added: 1,
                        lines_deleted: 1,
                        patch: Some("@@ -1 +1 @@\n-old\n+new\n".to_string()),
                        patch_omission_reason: None,
                        content: None,
                        content_omission_reason: Some(
                            crate::caseload::ContentOmissionReason::NotRequested,
                        ),
                    },
                );
            }
            let caseload = Caseload::new().with_intake(intake);

            let (snapshot, inline_canons) =
                materialize_closure_snapshot(&backend, &canons, &mut Cursor::new(b""), &caseload)
                    .expect("materialize live-disk snapshot");
            assert_eq!(snapshot.disk_root.as_deref(), Some(dir.path()));
            assert!(
                snapshot.file_contents.is_empty(),
                "materialize_closure_snapshot must not eagerly load target files"
            );

            let (discovered, disp) = resolve_cascade_discover(
                &CascadeDiscoverRequest {
                    canons: &canons,
                    inline_canons: &inline_canons,
                    snapshot: &snapshot,
                    intake_changed: true,
                },
                caseload,
                &TelemetrySession::noop(),
            )
            .expect("resolve_cascade_discover");
            assert_eq!(disp, StageDisposition::Executed);

            let disc = discovered.discovery.expect("discovery populated");
            assert_eq!(
                disc.triggers_join
                    .get(".canons/rust-tests-only.canon.md")
                    .cloned(),
                Some(vec!["src/with_tests.rs".to_string()])
            );
            assert_eq!(
                disc.triggers_join
                    .get(".canons/shebang-scripts.canon.md")
                    .cloned(),
                Some(vec!["scripts/helper".to_string()])
            );
        }
    }
}
