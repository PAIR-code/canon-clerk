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
use feeders::{load_optional_host_stored_config, map_discover_error};
use std::collections::BTreeMap;
use std::env;
use std::io::Read;
use std::path::{Path, PathBuf};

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

/// Live-process CLI bootstrap state capturing the workspace root, environment variables,
/// and optional pre-loaded host `StoredConfig` (`~/.config/canon-clerk/config.json`).
#[derive(Debug)]
pub(crate) struct LiveCliContext {
    /// Workspace root directory on disk.
    pub(crate) workspace_root: PathBuf,
    /// Captured process environment variables (or injected map in offline live-boundary tests).
    pub(crate) env: BTreeMap<String, String>,
    /// Pre-loaded host `config.json`, or `None` when no host config file exists.
    pub(crate) stored_config: Option<StoredConfig>,
}

impl LiveCliContext {
    /// Captures the current working directory, process environment variables, and optional host
    /// `config.json` in a single live-boundary bootstrap step.
    ///
    /// # Errors
    ///
    /// Returns [`CliError`] with exit code `1` if the current working directory cannot be
    /// resolved, or exit code `2` if the host `config.json` violates workspace isolation, POSIX
    /// permissions, JSON syntax, or schema validation.
    pub(crate) fn from_process() -> Result<Self, CliError> {
        let workspace_root = env::current_dir().map_err(|err| {
            CliError::runtime(format!(
                "Failed to determine current working directory: {err}"
            ))
        })?;
        let env_map: BTreeMap<String, String> = env::vars().collect();
        Self::from_env(workspace_root, env_map)
    }

    /// Constructs a live CLI context from an explicit `workspace_root` and `env` map, loading and
    /// validating the optional host `config.json` resolved from `env` (`XDG_CONFIG_HOME`, `HOME`,
    /// or `APPDATA`).
    ///
    /// # Errors
    ///
    /// Returns [`CliError`] with exit code `2` if the resolved host `config.json` lies inside
    /// `workspace_root`, fails POSIX permission checks, cannot be read or parsed, or fails schema
    /// validation.
    pub(crate) fn from_env(
        workspace_root: PathBuf,
        env: BTreeMap<String, String>,
    ) -> Result<Self, CliError> {
        let stored_config = load_optional_host_stored_config(&env, Some(&workspace_root))?;
        Ok(Self {
            workspace_root,
            env,
            stored_config,
        })
    }

    /// Returns a [`ClosureBackend::LiveDisk`] borrowing `self.workspace_root`.
    pub(crate) fn live_backend(&self) -> ClosureBackend<'_> {
        ClosureBackend::LiveDisk {
            workspace_root: &self.workspace_root,
        }
    }

    /// Builds a [`SchedulerContext`] borrowing `self.env`, `backend`, and `telemetry` alongside
    /// the pre-loaded optional host `StoredConfig`.
    pub(crate) fn scheduler_context<'a>(
        &'a self,
        backend: &'a ClosureBackend<'a>,
        telemetry: &'a TelemetrySession<'a>,
    ) -> SchedulerContext<'a> {
        SchedulerContext {
            env: &self.env,
            stored_config: self.stored_config.clone(),
            backend,
            telemetry,
        }
    }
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

    mod live_cli_context {
        use super::*;
        use std::fs;

        fn write_xdg_config(xdg_root: &Path, json_body: &str) {
            let cfg_dir = xdg_root.join("canon-clerk");
            fs::create_dir_all(&cfg_dir).expect("create config dir");
            let cfg_path = cfg_dir.join("config.json");
            fs::write(&cfg_path, json_body).expect("write config.json");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&cfg_path, fs::Permissions::from_mode(0o600))
                    .expect("restrict config.json permissions to 0o600");
            }
        }

        #[test]
        fn from_env_returns_none_when_no_config_env_vars_are_present() {
            let ws_dir = tempfile::tempdir().expect("temp workspace");
            let live = LiveCliContext::from_env(ws_dir.path().to_path_buf(), BTreeMap::new())
                .expect("empty env must not pierce ambient host config");
            assert_eq!(live.workspace_root, ws_dir.path());
            assert!(live.stored_config.is_none());
        }

        #[test]
        fn from_env_returns_none_when_xdg_dir_has_no_config_file() {
            let ws_dir = tempfile::tempdir().expect("temp workspace");
            let xdg_dir = tempfile::tempdir().expect("temp xdg");
            let env = BTreeMap::from([(
                "XDG_CONFIG_HOME".to_string(),
                xdg_dir.path().display().to_string(),
            )]);
            let live = LiveCliContext::from_env(ws_dir.path().to_path_buf(), env)
                .expect("missing config.json returns Ok(None)");
            assert!(live.stored_config.is_none());
        }

        #[test]
        fn from_env_loads_valid_host_config_and_wires_scheduler_context() {
            let ws_dir = tempfile::tempdir().expect("temp workspace");
            let xdg_dir = tempfile::tempdir().expect("temp xdg");
            write_xdg_config(
                xdg_dir.path(),
                r#"{
                    "defaults": { "provider": "google" },
                    "providers": { "google": { "apiKey": "live-ctx-test-key" } },
                    "nodes": { "docket": { "threshold": 0.72 } }
                }"#,
            );
            let env = BTreeMap::from([(
                "XDG_CONFIG_HOME".to_string(),
                xdg_dir.path().display().to_string(),
            )]);

            let live = LiveCliContext::from_env(ws_dir.path().to_path_buf(), env)
                .expect("valid host config must load");
            let stored = live
                .stored_config
                .as_ref()
                .expect("stored_config populated");
            assert_eq!(stored.default_provider(), Some("google"));

            let backend = live.live_backend();
            assert!(matches!(
                backend,
                ClosureBackend::LiveDisk { workspace_root } if workspace_root == ws_dir.path()
            ));
            let telemetry = TelemetrySession::noop();
            let ctx = live.scheduler_context(&backend, &telemetry);
            assert_eq!(ctx.stored_config, live.stored_config);
            assert_eq!(
                ctx.env.get("XDG_CONFIG_HOME").map(String::as_str),
                Some(xdg_dir.path().to_string_lossy().as_ref())
            );
        }

        #[test]
        fn from_env_fails_with_usage_exit_code_on_malformed_config() {
            let ws_dir = tempfile::tempdir().expect("temp workspace");
            let xdg_dir = tempfile::tempdir().expect("temp xdg");
            write_xdg_config(xdg_dir.path(), "{ invalid json");
            let env = BTreeMap::from([(
                "XDG_CONFIG_HOME".to_string(),
                xdg_dir.path().display().to_string(),
            )]);

            let err = LiveCliContext::from_env(ws_dir.path().to_path_buf(), env)
                .expect_err("malformed config.json must fail");
            assert_eq!(err.exit_code(), 2);
        }

        #[test]
        fn from_env_rejects_host_config_located_inside_workspace_root() {
            let ws_dir = tempfile::tempdir().expect("temp workspace");
            let nested_xdg = ws_dir.path().join(".xdg");
            write_xdg_config(&nested_xdg, r#"{ "defaults": { "provider": "google" } }"#);
            let env = BTreeMap::from([(
                "XDG_CONFIG_HOME".to_string(),
                nested_xdg.display().to_string(),
            )]);

            let err = LiveCliContext::from_env(ws_dir.path().to_path_buf(), env)
                .expect_err("config inside workspace_root must be rejected");
            assert_eq!(err.exit_code(), 2);
        }
    }
}
