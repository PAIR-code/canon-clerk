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

//! Statically typed Advisory Track cascade spine:
//! `survey → configure → screen → apprise → advise`.
//!
//! Each Advisory subcommand (`screen`, `apprise`, `advise`) projects a narrow [`AdvisoryPlan`]
//! from its `clap::Args` and delegates Survey Feeder execution, invalidation, pre-populated
//! short-circuits, guarded JIT `configure`, `screen` gate enforcement, and `StageDisposition`
//! watermarks here.

mod options;
mod steps;

pub(crate) use options::{AdvisoryPlan, AppriseStageConfig, ScreenStageConfig};

use super::feeders::{
    CascadeSurveyRequest, EnvironmentOptionsRequest, build_live_model_provider,
    resolve_cascade_survey, resolve_closure_environment_options, run_environment_configure,
};
use super::{ClosureBackend, SchedulerContext, has_provider_overrides};
use crate::caseload::{Caseload, HeuristicNode};
use crate::cli::CliError;
use crate::cli::provenance::StageDisposition;
use crate::configure::{ConfigureScope, can_fast_forward_existing_config};
use crate::discover::WorkspaceSnapshot;
use crate::provider::StructuredModelProvider;
use options::resolve_stage_options;
use steps::{
    AdvisoryExecContext, check_post_apprise_short_circuit, check_screen_gate,
    execute_configured_spine,
};

/// Terminal Advisory Track stage requested by the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum AdvisoryTarget {
    Screen,
    Apprise,
    Advise,
}

impl AdvisoryTarget {
    pub(super) const fn includes_apprise(self) -> bool {
        matches!(self, Self::Apprise | Self::Advise)
    }

    pub(super) const fn includes_advise(self) -> bool {
        matches!(self, Self::Advise)
    }
}

/// Per-stage provenance dispositions recorded across the Advisory cascade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AdvisoryDispositions {
    pub(crate) survey: StageDisposition,
    pub(crate) configure: StageDisposition,
    pub(crate) screen: StageDisposition,
    pub(crate) apprise: StageDisposition,
    pub(crate) advise: StageDisposition,
}

/// Exhaustive terminal outcome of [`run_advisory_cascade`].
pub(crate) enum AdvisoryOutcome {
    /// Cascade reached `plan.target` (or synthesized an empty/all-baseline advisory).
    Completed {
        caseload: Caseload,
        dispositions: AdvisoryDispositions,
    },
    /// Upstream `screen` gated the inquiry as `out_of_scope` or `non_actionable`.
    ShortCircuitedNonEligible {
        caseload: Caseload,
        dispositions: AdvisoryDispositions,
    },
    /// Upstream `screen` halted the inquiry as `adversarial`.
    HaltedAdversarial {
        caseload: Caseload,
        dispositions: AdvisoryDispositions,
    },
}

/// Executes the Advisory Track cascade (`survey → configure → screen → apprise → advise`) up to
/// `plan.target`, honoring pre-populated fast-forwards, override invalidation, and short-circuits.
///
/// # Errors
/// Returns [`CliError`] with exit code `2` on invalid stage options, missing credentials, or
/// model provider failures, and exit code `1` on workspace I/O errors.
pub(crate) fn run_advisory_cascade(
    plan: &AdvisoryPlan<'_>,
    caseload: Caseload,
    snapshot: Option<&mut WorkspaceSnapshot>,
    ctx: &SchedulerContext<'_>,
) -> Result<AdvisoryOutcome, CliError> {
    let (mut caseload, survey_disp) = resolve_cascade_survey(
        &CascadeSurveyRequest {
            policy: plan.survey,
            env: ctx.env,
            source: plan.survey_source,
        },
        caseload,
        ctx.telemetry,
    )?;

    invalidate_advisory_namespaces(plan, &mut caseload);

    if let Some(early) = check_pre_populated_short_circuits(plan.target, &caseload, survey_disp) {
        return Ok(early);
    }

    let required_nodes = required_advisory_nodes(plan.target, &caseload);
    let configure_options = resolve_closure_environment_options(EnvironmentOptionsRequest {
        provider: plan.provider,
        node_models: plan.node_models.clone(),
        scope: ConfigureScope::closure(required_nodes),
        stored_config: ctx.stored_config.clone(),
        env: ctx.env,
    })?;
    let retry_policy = plan
        .transport
        .resolve_retry_policy(ctx.env, configure_options.stored_config.as_ref())?;
    let config_was_present =
        can_fast_forward_existing_config(&configure_options, caseload.config.as_ref());

    let configured = run_environment_configure(&configure_options, Some(caseload), ctx.telemetry)?;
    let configure_disp = if config_was_present {
        StageDisposition::PrePopulated
    } else {
        StageDisposition::Executed
    };
    let cfg_snapshot = configured.config.clone().unwrap_or_default();
    let stage_opts = resolve_stage_options(
        plan,
        ctx.env,
        configure_options.stored_config.as_ref(),
        &cfg_snapshot,
    )?;

    let live_provider;
    let active_provider: &dyn StructuredModelProvider = match ctx.backend {
        ClosureBackend::Hermetic { provider, .. } => *provider,
        ClosureBackend::LiveDisk { .. } => {
            live_provider =
                build_live_model_provider(&configure_options, &cfg_snapshot, retry_policy)?;
            &live_provider
        }
    };

    let initial_disps = AdvisoryDispositions {
        survey: survey_disp,
        configure: configure_disp,
        screen: StageDisposition::Executed,
        apprise: StageDisposition::Executed,
        advise: StageDisposition::Executed,
    };
    let mut exec = AdvisoryExecContext {
        snapshot,
        backend: ctx.backend,
        provider: active_provider,
        telemetry: ctx.telemetry,
    };
    execute_configured_spine(
        plan.target,
        configured,
        initial_disps,
        &stage_opts,
        &mut exec,
    )
}

fn invalidate_advisory_namespaces(plan: &AdvisoryPlan<'_>, caseload: &mut Caseload) {
    let provider_overridden = has_provider_overrides(plan.provider);
    if plan.target == AdvisoryTarget::Screen || plan.screen.has_cli_overrides || provider_overridden
    {
        caseload.screening = None;
        if plan.target.includes_apprise() {
            caseload.apprisal = None;
        }
    }
    if plan.target == AdvisoryTarget::Apprise
        || plan.apprise.is_some_and(|a| a.has_cli_overrides)
        || (plan.target.includes_apprise() && provider_overridden)
    {
        caseload.apprisal = None;
    }
    if plan.target.includes_advise() {
        caseload.advisory = None;
    }
}

fn check_pre_populated_short_circuits(
    target: AdvisoryTarget,
    caseload: &Caseload,
    survey_disp: StageDisposition,
) -> Option<AdvisoryOutcome> {
    if !target.includes_apprise() {
        return None;
    }
    let pre_disps = AdvisoryDispositions {
        survey: survey_disp,
        configure: StageDisposition::PrePopulated,
        screen: StageDisposition::PrePopulated,
        apprise: StageDisposition::PrePopulated,
        advise: StageDisposition::PrePopulated,
    };
    if let Some(gated) = check_screen_gate(target, caseload, pre_disps) {
        return Some(gated);
    }
    if target.includes_advise() {
        return check_post_apprise_short_circuit(caseload, pre_disps);
    }
    None
}

fn required_advisory_nodes(target: AdvisoryTarget, caseload: &Caseload) -> Vec<HeuristicNode> {
    let mut nodes = Vec::new();
    if caseload.screening.is_none() || target == AdvisoryTarget::Screen {
        nodes.push(HeuristicNode::Screen);
    }
    if target.includes_apprise()
        && (caseload.apprisal.is_none() || target == AdvisoryTarget::Apprise)
    {
        nodes.push(HeuristicNode::Apprise);
    }
    if target.includes_advise() {
        nodes.push(HeuristicNode::Advise);
    }
    nodes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caseload::{
        ApprisalStatus, CanonApprisalAssessment, CaseloadApprisal, CaseloadConfig, CaseloadIntake,
        CaseloadScreening, CaseloadSurvey, InquiryKind, SalienceStatus, ScreeningOutcome,
        ScreeningScores,
    };
    use crate::cli::args::{ProviderConfigArgs, ProviderTransportArgs};
    use crate::cli::scheduler::feeders::SurveySource;
    use crate::cli::survey::SurveyPolicyArgs;
    use crate::provider::{
        DecisionRequest, DecisionResponse, GenerationRequest, GenerationResponse, ProviderError,
        TokenUsage,
    };
    use crate::telemetry::TelemetrySession;
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    use std::time::Duration;

    struct CountingDecisionProvider {
        calls: Mutex<usize>,
        scores: BTreeMap<String, f64>,
    }

    impl CountingDecisionProvider {
        fn with_scores(scores: BTreeMap<String, f64>) -> Self {
            Self {
                calls: Mutex::new(0),
                scores,
            }
        }

        fn call_count(&self) -> usize {
            *self.calls.lock().expect("lock calls")
        }
    }

    impl StructuredModelProvider for CountingDecisionProvider {
        fn generate_structured(
            &self,
            _request: &GenerationRequest,
        ) -> Result<GenerationResponse, ProviderError> {
            panic!("unexpected generate_structured call in unit test")
        }

        fn evaluate_decisions(
            &self,
            request: &DecisionRequest,
        ) -> Result<DecisionResponse, ProviderError> {
            *self.calls.lock().expect("lock calls") += 1;
            let mut out = BTreeMap::new();
            for key in request.questions.keys() {
                out.insert(key.clone(), self.scores.get(key).copied().unwrap_or(0.95));
            }
            Ok(DecisionResponse {
                scores: out,
                resolved_model: "gemini-decision-2".to_string(),
                latency: Duration::from_millis(10),
                usage: TokenUsage::default(),
            })
        }
    }

    fn base_caseload_with_intent() -> Caseload {
        Caseload::new()
            .with_intake(CaseloadIntake {
                intent: Some("Add a new CLI flag".to_string()),
                ..CaseloadIntake::default()
            })
            .with_survey(CaseloadSurvey::default())
            .with_config(CaseloadConfig::default())
    }

    mod short_circuits {
        use super::*;

        #[test]
        fn pre_populated_adversarial_screen_halts_without_provider_calls() {
            let provider = CountingDecisionProvider::with_scores(BTreeMap::new());
            let workspace = WorkspaceSnapshot::default();
            let mut snapshot = WorkspaceSnapshot::default();
            let backend = ClosureBackend::Hermetic {
                workspace: &workspace,
                provider: &provider,
            };
            let env = BTreeMap::new();
            let telemetry = TelemetrySession::noop();
            let ctx = SchedulerContext {
                env: &env,
                stored_config: None,
                backend: &backend,
                telemetry: &telemetry,
            };

            let caseload = base_caseload_with_intent().with_screening(CaseloadScreening {
                outcome: ScreeningOutcome::Adversarial,
                kind: InquiryKind::ChangeProposal,
                survey_grounded: false,
                threshold: Some(0.5),
                scores: ScreeningScores {
                    good_faith: 0.10,
                    in_scope: None,
                    actionable: 0.80,
                    bug_report: 0.10,
                    change_proposal: 0.85,
                    question: 0.10,
                },
            });

            let survey = SurveyPolicyArgs::default();
            let provider_args = ProviderConfigArgs::default();
            let transport = ProviderTransportArgs::default();
            let plan = AdvisoryPlan {
                target: AdvisoryTarget::Apprise,
                survey: &survey,
                survey_source: SurveySource::EmptyHermetic,
                provider: &provider_args,
                node_models: BTreeMap::new(),
                transport: &transport,
                screen: ScreenStageConfig {
                    threshold: 0.5,
                    has_cli_overrides: false,
                },
                apprise: Some(AppriseStageConfig {
                    threshold: 0.5,
                    batch_size: None,
                    concurrency: None,
                    has_cli_overrides: false,
                }),
            };

            let outcome = run_advisory_cascade(&plan, caseload, Some(&mut snapshot), &ctx)
                .expect("cascade succeeds with adversarial halt");
            assert!(matches!(outcome, AdvisoryOutcome::HaltedAdversarial { .. }));
            assert_eq!(provider.call_count(), 0);
        }

        #[test]
        fn pre_populated_all_baseline_advise_short_circuits_without_provider_calls() {
            let provider = CountingDecisionProvider::with_scores(BTreeMap::new());
            let workspace = WorkspaceSnapshot::default();
            let mut snapshot = WorkspaceSnapshot::default();
            let backend = ClosureBackend::Hermetic {
                workspace: &workspace,
                provider: &provider,
            };
            let env = BTreeMap::new();
            let telemetry = TelemetrySession::noop();
            let ctx = SchedulerContext {
                env: &env,
                stored_config: None,
                backend: &backend,
                telemetry: &telemetry,
            };

            let mut assessments = BTreeMap::new();
            let mut item =
                CanonApprisalAssessment::new("summary", 0.90, ApprisalStatus::Applicable);
            item.salience_status = Some(SalienceStatus::Baseline);
            assessments.insert(".canons/a.canon.md".to_string(), item);
            let caseload = base_caseload_with_intent()
                .with_screening(CaseloadScreening {
                    outcome: ScreeningOutcome::Eligible,
                    kind: InquiryKind::ChangeProposal,
                    survey_grounded: false,
                    threshold: Some(0.5),
                    scores: ScreeningScores {
                        good_faith: 0.95,
                        in_scope: None,
                        actionable: 0.90,
                        bug_report: 0.05,
                        change_proposal: 0.92,
                        question: 0.05,
                    },
                })
                .with_apprisal(CaseloadApprisal {
                    assessments,
                    ..CaseloadApprisal::default()
                });

            let survey = SurveyPolicyArgs::default();
            let provider_args = ProviderConfigArgs::default();
            let transport = ProviderTransportArgs::default();
            let plan = AdvisoryPlan {
                target: AdvisoryTarget::Advise,
                survey: &survey,
                survey_source: SurveySource::EmptyHermetic,
                provider: &provider_args,
                node_models: BTreeMap::new(),
                transport: &transport,
                screen: ScreenStageConfig {
                    threshold: 0.5,
                    has_cli_overrides: false,
                },
                apprise: Some(AppriseStageConfig {
                    threshold: 0.5,
                    batch_size: None,
                    concurrency: None,
                    has_cli_overrides: false,
                }),
            };

            let outcome = run_advisory_cascade(&plan, caseload, Some(&mut snapshot), &ctx)
                .expect("all-baseline short-circuit");
            match outcome {
                AdvisoryOutcome::Completed {
                    caseload,
                    dispositions,
                } => {
                    assert_eq!(dispositions.advise, StageDisposition::SkippedAllBaseline);
                    assert!(caseload.advisory.is_some());
                }
                _ => panic!("expected Completed all-baseline outcome"),
            }
            assert_eq!(provider.call_count(), 0);
        }
    }
}
