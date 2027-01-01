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

use super::*;
use crate::admit::ENV_ADMIT_THRESHOLD;
use crate::canon::ParseCanonOptions;
use crate::cli::{Cli, Commands};
use crate::docket::ENV_DOCKET_THRESHOLD;
use crate::provider::{
    DecisionRequest, DecisionResponse, GenerationRequest, GenerationResponse, ProviderError,
    TokenUsage,
};
use clap::Parser;
use std::fs;
use std::io::Cursor;
use std::path::Path;
use tempfile::TempDir;

#[derive(Clone, Copy)]
struct StageScores {
    docket: f64,
    admit: f64,
    dismiss: f64,
}

struct FixedScoreProvider {
    scores: StageScores,
}

impl FixedScoreProvider {
    fn new(scores: StageScores) -> Self {
        Self { scores }
    }
}

impl StructuredModelProvider for FixedScoreProvider {
    fn generate_structured(
        &self,
        _request: &GenerationRequest,
    ) -> Result<GenerationResponse, ProviderError> {
        panic!("dismiss CLI must not invoke generate_structured")
    }

    fn evaluate_decisions(
        &self,
        request: &DecisionRequest,
    ) -> Result<DecisionResponse, ProviderError> {
        let mut scores = BTreeMap::new();
        for key in request.questions.keys() {
            let score = if key.contains("::") {
                self.scores.admit
            } else if key.starts_with(".canons/") {
                self.scores.docket
            } else {
                self.scores.dismiss
            };
            scores.insert(key.clone(), score);
        }
        Ok(DecisionResponse {
            scores,
            usage: TokenUsage {
                prompt_tokens: 100,
                completion_tokens: 20,
                reasoning_tokens: 0,
                total_tokens: 120,
            },
            latency: std::time::Duration::from_millis(10),
            resolved_model: request.model_specifier.clone(),
        })
    }
}

fn parse_dismiss(argv: &[&str]) -> DismissArgs {
    let cli = Cli::try_parse_from(argv).expect("parse dismiss args");
    match cli.command {
        Some(Commands::Dismiss(args)) => args,
        other => panic!("expected Dismiss command, got {other:?}"),
    }
}

fn sample_workspace() -> WorkspaceSnapshot {
    WorkspaceSnapshot::new()
        .with_file("src/cli/dismiss.rs")
        .with_canon_markdown(
            "---\ntrigger-policy-chain:\n  - allow: \"src/cli/**\"\n---\n# CLI Flags Must Support Env Var Fallbacks\n\nCLI flags MUST define an environment variable fallback.\n",
            &ParseCanonOptions::with_source_ref(
                ".canons/cli/cli-flags-must-support-env-var-fallbacks.md",
            ),
        )
}

fn write_host_config(xdg_root: &Path, json_body: &str) {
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

fn isolated_env_with_xdg(xdg_root: &Path) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    env.insert(
        "XDG_CONFIG_HOME".to_string(),
        xdg_root.to_string_lossy().into_owned(),
    );
    env
}

mod host_stored_config_loading {
    use super::*;

    #[test]
    fn loads_credentials_and_node_overrides_from_host_config() {
        let xdg = TempDir::new().expect("create tempdir");
        write_host_config(
            xdg.path(),
            r#"{
              "providers": {
                "google": {
                  "apiKey": "stored-google-test-key"
                }
              },
              "nodes": {
                "docket": {
                  "threshold": 0.70
                },
                "admit": {
                  "threshold": 0.65
                },
                "dismiss": {
                  "model": "google:gemini-decision-1",
                  "concurrency": 2
                }
              }
            }"#,
        );

        let ws = sample_workspace();
        let env = isolated_env_with_xdg(xdg.path());
        let provider = FixedScoreProvider::new(StageScores {
            docket: 0.85,
            admit: 0.80,
            dismiss: 0.90,
        });
        let args = parse_dismiss(&["canon-clerk", "dismiss", "src/cli/dismiss.rs", "--json"]);
        let mut stdin = Cursor::new(b"");
        let mut stdout = Vec::new();

        let caseload = run_dismiss_with_host_config_and_backend(
            &args,
            &env,
            &ClosureBackend::Hermetic {
                workspace: &ws,
                provider: &provider,
            },
            &mut stdin,
            &mut stdout,
            &TelemetrySession::noop(),
        )
        .expect("dismiss must resolve credentials and node settings from host StoredConfig");

        let cfg = caseload.config.as_ref().expect("config snapshot populated");
        assert_eq!(
            cfg.model_for(HeuristicNode::Dismiss),
            Some("google:gemini-decision-1")
        );
        assert!(caseload.dismissal.is_some());
    }

    #[test]
    fn honors_stored_thresholds_when_cli_and_env_omitted() {
        let xdg = TempDir::new().expect("create tempdir");
        write_host_config(
            xdg.path(),
            r#"{
              "providers": {
                "google": {
                  "apiKey": "stored-google-test-key"
                }
              },
              "nodes": {
                "docket": {
                  "threshold": 0.95
                }
              }
            }"#,
        );

        let ws = sample_workspace();
        let env = isolated_env_with_xdg(xdg.path());
        let provider = FixedScoreProvider::new(StageScores {
            docket: 0.80,
            admit: 0.90,
            dismiss: 0.90,
        });
        let args = parse_dismiss(&["canon-clerk", "dismiss", "src/cli/dismiss.rs"]);
        let mut stdin = Cursor::new(b"");
        let mut stdout = Vec::new();

        let caseload = run_dismiss_with_host_config_and_backend(
            &args,
            &env,
            &ClosureBackend::Hermetic {
                workspace: &ws,
                provider: &provider,
            },
            &mut stdin,
            &mut stdout,
            &TelemetrySession::noop(),
        )
        .expect(
            "dismiss should short-circuit cleanly when stored docket threshold drops all cases",
        );

        let docket = caseload.docket.as_ref().expect("docket populated");
        assert_eq!(docket.threshold, Some(0.95));
        assert!(docket.active_docket.is_empty());
    }

    #[test]
    fn fails_with_missing_api_key_when_host_config_absent() {
        let xdg = TempDir::new().expect("create tempdir");
        let ws = sample_workspace();
        let env = isolated_env_with_xdg(xdg.path());
        let provider = FixedScoreProvider::new(StageScores {
            docket: 0.85,
            admit: 0.80,
            dismiss: 0.90,
        });
        let args = parse_dismiss(&["canon-clerk", "dismiss", "src/cli/dismiss.rs"]);
        let mut stdin = Cursor::new(b"");
        let mut stdout = Vec::new();

        let err = run_dismiss_with_host_config_and_backend(
            &args,
            &env,
            &ClosureBackend::Hermetic {
                workspace: &ws,
                provider: &provider,
            },
            &mut stdin,
            &mut stdout,
            &TelemetrySession::noop(),
        )
        .expect_err("missing host config and missing env API key must fail");

        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("GEMINI_API_KEY"));
    }

    #[test]
    fn fails_fast_on_malformed_host_config() {
        let xdg = TempDir::new().expect("create tempdir");
        write_host_config(xdg.path(), "{ not valid json");

        let ws = sample_workspace();
        let env = isolated_env_with_xdg(xdg.path());
        let provider = FixedScoreProvider::new(StageScores {
            docket: 0.85,
            admit: 0.80,
            dismiss: 0.90,
        });
        let args = parse_dismiss(&["canon-clerk", "dismiss", "src/cli/dismiss.rs"]);
        let mut stdin = Cursor::new(b"");
        let mut stdout = Vec::new();

        let err = run_dismiss_with_host_config_and_backend(
            &args,
            &env,
            &ClosureBackend::Hermetic {
                workspace: &ws,
                provider: &provider,
            },
            &mut stdin,
            &mut stdout,
            &TelemetrySession::noop(),
        )
        .expect_err("malformed config.json must fail with usage error");

        assert_eq!(err.exit_code(), 2);
    }
}

mod precedence_and_injection_boundaries {
    use super::*;

    #[test]
    fn cli_and_env_override_stored_config_thresholds_and_model() {
        let xdg = TempDir::new().expect("create tempdir");
        write_host_config(
            xdg.path(),
            r#"{
              "providers": {
                "google": {
                  "apiKey": "stored-google-test-key"
                }
              },
              "nodes": {
                "docket": {
                  "threshold": 0.95
                },
                "admit": {
                  "threshold": 0.95
                },
                "dismiss": {
                  "model": "google:gemini-decision-1"
                }
              }
            }"#,
        );

        let ws = sample_workspace();
        let mut env = isolated_env_with_xdg(xdg.path());
        env.insert(ENV_DOCKET_THRESHOLD.to_string(), "0.60".to_string());
        env.insert(ENV_ADMIT_THRESHOLD.to_string(), "0.70".to_string());

        let provider = FixedScoreProvider::new(StageScores {
            docket: 0.85,
            admit: 0.80,
            dismiss: 0.90,
        });
        let args = parse_dismiss(&[
            "canon-clerk",
            "dismiss",
            "src/cli/dismiss.rs",
            "--admit-threshold",
            "0.40",
            "--dismiss-model",
            "google:gemini-decision-2",
        ]);
        let mut stdin = Cursor::new(b"");
        let mut stdout = Vec::new();

        let caseload = run_dismiss_with_host_config_and_backend(
            &args,
            &env,
            &ClosureBackend::Hermetic {
                workspace: &ws,
                provider: &provider,
            },
            &mut stdin,
            &mut stdout,
            &TelemetrySession::noop(),
        )
        .expect("env and CLI flags must override stored config");

        let docket = caseload.docket.as_ref().expect("docket populated");
        assert_eq!(docket.threshold, Some(0.60));
        let evidence = caseload.evidence.as_ref().expect("evidence populated");
        assert_eq!(evidence.threshold, Some(0.40));
        let cfg = caseload.config.as_ref().expect("config populated");
        assert_eq!(
            cfg.model_for(HeuristicNode::Dismiss),
            Some("google:gemini-decision-2")
        );
    }

    #[test]
    fn explicit_none_stored_config_does_not_read_host_config() {
        let xdg = TempDir::new().expect("create tempdir");
        write_host_config(
            xdg.path(),
            r#"{
              "providers": {
                "google": {
                  "apiKey": "stored-google-test-key"
                }
              }
            }"#,
        );

        let ws = sample_workspace();
        let env = isolated_env_with_xdg(xdg.path());
        let provider = FixedScoreProvider::new(StageScores {
            docket: 0.85,
            admit: 0.80,
            dismiss: 0.90,
        });
        let args = parse_dismiss(&["canon-clerk", "dismiss", "src/cli/dismiss.rs"]);
        let mut stdin = Cursor::new(b"");
        let mut stdout = Vec::new();

        let err = run_dismiss_with_snapshot_and_provider(
            &args,
            &env,
            None,
            &ws,
            &provider,
            &mut stdin,
            &mut stdout,
        )
        .expect_err("explicit stored_config=None must not pierce host config");

        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("GEMINI_API_KEY"));
    }
}
