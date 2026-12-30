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

//! Statically typed Adjudication Track cascade spine:
//! `classify? → docket → admit → dismiss → vet → audit`.
//!
//! Each Adjudication subcommand (`docket`, `admit`, `dismiss`, `vet`, `audit`) projects a narrow
//! [`AdjudicationPlan`] from its `clap::Args` and delegates closure orchestration, invalidation,
//! JIT `configure`, lazy `classify`, short-circuits, and `StageDisposition` watermarks here.

mod options;
mod steps;

pub(crate) use options::{
    AdjudicationPlan, AdmitStageConfig, AuditStageConfig, DismissStageConfig, DocketStageConfig,
    VetStageConfig,
};

use super::feeders::{
    EnvironmentOptionsRequest, build_live_model_provider, resolve_closure_environment_options,
    run_environment_configure_checked,
};
use super::{ClosureBackend, SchedulerContext, is_provider_changed};
use crate::caseload::{
    Caseload, CaseloadConfig, CaseloadDismissal, CaseloadEvidence, CaseloadVerdict,
    CaseloadVetting, HeuristicNode,
};
use crate::cli::CliError;
use crate::cli::audit::OnMissingCredentials;
use crate::cli::hydration::materialize_base_workspace_references;
use crate::cli::provenance::StageDisposition;
use crate::configure::{
    ConfigureError, ConfigureOptions, ConfigureScope, can_fast_forward_existing_config,
    resolve_provider_connections,
};
use crate::discover::WorkspaceSnapshot;
use crate::provider::{MultiModelProvider, RetryPolicy, StructuredModelProvider};
use crate::telemetry::TelemetrySession;
use options::resolve_stage_options;
use steps::{
    StageExecContext, execute_configured_spine, fold_vetted_to_verdict, maybe_run_lazy_classify,
};

/// Terminal Adjudication Track stage requested by the caller.
///
/// `AdjudicationTarget::Vet` provides the shared prefix-through-`vet` boundary consumed by
/// `canon-clerk vet` (and reusable by downstream assessment workflows).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum AdjudicationTarget {
    Docket,
    Admit,
    Dismiss,
    Vet,
    Audit,
}

impl AdjudicationTarget {
    pub(super) const fn includes_admit(self) -> bool {
        !matches!(self, Self::Docket)
    }

    pub(super) const fn includes_dismiss(self) -> bool {
        matches!(self, Self::Dismiss | Self::Vet | Self::Audit)
    }

    pub(super) const fn includes_vet(self) -> bool {
        matches!(self, Self::Vet | Self::Audit)
    }

    pub(super) const fn includes_audit(self) -> bool {
        matches!(self, Self::Audit)
    }
}

/// Per-stage provenance dispositions recorded across the Adjudication cascade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AdjudicationDispositions {
    pub(crate) configure: StageDisposition,
    pub(crate) docket: StageDisposition,
    pub(crate) admit: StageDisposition,
    pub(crate) dismiss: StageDisposition,
    pub(crate) vet: StageDisposition,
    pub(crate) audit: StageDisposition,
}

/// Exhaustive outcome of running the Adjudication Track cascade.
pub(crate) enum AdjudicationOutcome {
    /// Cascade completed (or short-circuited cleanly on empty docket / zero evidence / all dismissed / all vetted).
    Completed {
        caseload: Caseload,
        dispositions: AdjudicationDispositions,
    },
    /// `audit --on-missing-credentials skip` bypassed execution because a required provider key was absent.
    SkippedMissingCredentials {
        caseload: Caseload,
        missing_provider_slug: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PrePopulatedStages {
    pub(super) docket: bool,
    pub(super) evidence: bool,
    pub(super) dismissal: bool,
    pub(super) vetting: bool,
}

impl PrePopulatedStages {
    fn compute(plan: &AdjudicationPlan<'_>, caseload: &Caseload) -> Self {
        let provider_changed =
            is_provider_changed(plan.provider.provider.as_deref(), caseload.config.as_ref());
        let docket_overrides = plan.docket.has_cli_overrides;
        let admit_overrides = plan.admit.is_some_and(|a| a.has_cli_overrides);
        let dismiss_model_override = plan.dismiss.is_some_and(|d| d.has_model_override);
        let vet_overrides = plan.vet.is_some_and(|v| v.has_cli_overrides);

        let docket = plan.target.includes_admit()
            && caseload.docket.is_some()
            && !docket_overrides
            && !provider_changed;
        let evidence = plan.target.includes_dismiss()
            && caseload.evidence.is_some()
            && !admit_overrides
            && !docket_overrides
            && !provider_changed;
        let dismissal = plan.target.includes_vet()
            && caseload.dismissal.is_some()
            && evidence
            && !dismiss_model_override;
        let vetting = plan.target.includes_audit()
            && caseload.vetting.is_some()
            && evidence
            && !vet_overrides;

        Self {
            docket,
            evidence,
            dismissal,
            vetting,
        }
    }

    fn required_nodes(self, target: AdjudicationTarget, caseload: &Caseload) -> Vec<HeuristicNode> {
        let mut nodes = Vec::new();
        if !self.docket && !self.evidence && !self.vetting {
            if crate::classify::needs_pipeline_classification(caseload) {
                nodes.push(HeuristicNode::Classify);
            }
            nodes.push(HeuristicNode::Docket);
        }
        if target.includes_admit() && !self.evidence {
            nodes.push(HeuristicNode::Admit);
        }
        if target.includes_dismiss() && !self.dismissal && !self.vetting {
            nodes.push(HeuristicNode::Dismiss);
        }
        if target.includes_vet() && !self.vetting {
            nodes.push(HeuristicNode::Vet);
        }
        if target.includes_audit() {
            nodes.push(HeuristicNode::Audit);
        }
        nodes
    }
}

/// Executes the statically typed Adjudication Track cascade up to `plan.target`.
///
/// Expects Filing Feeder stages (`intake` → `discover` → `validate`) to have already run on
/// `caseload` with non-empty validated candidates. Handles pre-populated short-circuits,
/// workspace reference hydration, JIT `configure`, lazy `classify`, and sequential stage
/// execution with `StageDisposition` provenance tracking.
///
/// # Errors
/// Returns [`CliError`] with usage exit code `2` on invalid stage options, retired environment
/// variables, missing provider credentials (unless `audit --on-missing-credentials skip` is set),
/// or provider/stage evaluation errors, and runtime exit code `1` on workspace hydration failures.
pub(crate) fn run_adjudication_cascade(
    plan: &AdjudicationPlan<'_>,
    mut caseload: Caseload,
    snapshot: &mut WorkspaceSnapshot,
    ctx: &SchedulerContext<'_>,
) -> Result<AdjudicationOutcome, CliError> {
    let pre = PrePopulatedStages::compute(plan, &caseload);
    if let Some(short_circuit) = try_pre_populated_short_circuit(plan, &caseload, pre) {
        return Ok(short_circuit);
    }

    if plan.target.includes_dismiss() {
        materialize_base_workspace_references(&caseload, snapshot, ctx.backend)?;
    }

    let required_nodes = pre.required_nodes(plan.target, &caseload);
    let configure_options = resolve_closure_environment_options(EnvironmentOptionsRequest {
        provider: plan.provider,
        node_models: plan.node_models.clone(),
        scope: ConfigureScope::closure(required_nodes),
        stored_config: ctx.stored_config.clone(),
        env: ctx.env,
    })?;
    let stored = configure_options.stored_config.as_ref();
    let retry_policy = plan.transport.resolve_retry_policy(ctx.env, stored)?;
    let explicit_timeout = plan.transport.resolve_explicit_timeout(ctx.env, stored)?;
    let config_was_present =
        can_fast_forward_existing_config(&configure_options, caseload.config.as_ref());

    clear_target_sections(plan.target, pre, &mut caseload);

    let on_missing = plan
        .audit
        .map_or(OnMissingCredentials::Fail, |a| a.on_missing_credentials);
    let configured =
        match run_configure_or_skip(&configure_options, caseload, on_missing, ctx.telemetry)? {
            Ok(c) => c,
            Err(skipped) => return Ok(skipped),
        };

    let cfg_snapshot = configured.config.clone().unwrap_or_default();
    let stage_opts = resolve_stage_options(plan, ctx.env, stored, &cfg_snapshot, explicit_timeout)?;

    let live_instance;
    let active_provider: &dyn StructuredModelProvider = match ctx.backend {
        ClosureBackend::Hermetic { provider, .. } => *provider,
        ClosureBackend::LiveDisk { .. } => {
            match build_live_provider_or_skip(
                &configure_options,
                &cfg_snapshot,
                retry_policy,
                on_missing,
            )? {
                Ok(instance) => {
                    live_instance = instance;
                    &live_instance
                }
                Err(missing_provider_slug) => {
                    return Ok(AdjudicationOutcome::SkippedMissingCredentials {
                        caseload: configured,
                        missing_provider_slug,
                    });
                }
            }
        }
    };

    let configure_disp = if config_was_present {
        StageDisposition::PrePopulated
    } else {
        StageDisposition::Executed
    };

    let configured = maybe_run_lazy_classify(
        pre.docket || pre.evidence || pre.vetting,
        configured,
        plan.classify,
        ctx.env,
        stored,
        stage_opts.docket.timeout,
        &StageExecContext {
            snapshot,
            backend: ctx.backend,
            provider: active_provider,
            telemetry: ctx.telemetry,
        },
    )?;

    let mut exec = StageExecContext {
        snapshot,
        backend: ctx.backend,
        provider: active_provider,
        telemetry: ctx.telemetry,
    };
    execute_configured_spine(
        plan.target,
        configured,
        configure_disp,
        pre,
        &stage_opts,
        &mut exec,
    )
}

fn clear_target_sections(
    target: AdjudicationTarget,
    pre: PrePopulatedStages,
    caseload: &mut Caseload,
) {
    match target {
        AdjudicationTarget::Docket => {
            caseload.docket = None;
        }
        AdjudicationTarget::Admit => {
            caseload.evidence = None;
        }
        AdjudicationTarget::Dismiss => {
            caseload.dismissal = None;
            caseload.vetting = None;
            caseload.verdict = None;
        }
        AdjudicationTarget::Vet => {
            if !pre.dismissal {
                caseload.dismissal = None;
            }
            caseload.vetting = None;
            caseload.verdict = None;
        }
        AdjudicationTarget::Audit => {
            caseload.verdict = None;
        }
    }
}

fn try_pre_populated_short_circuit(
    plan: &AdjudicationPlan<'_>,
    caseload: &Caseload,
    pre: PrePopulatedStages,
) -> Option<AdjudicationOutcome> {
    if plan.target == AdjudicationTarget::Audit
        && pre.vetting
        && !has_escalated_cases(caseload)
        && let Some(vetting) = caseload.vetting.as_ref()
        && vetting.is_all_vetted()
    {
        let audit_threshold = plan.audit.map_or(0.5, |a| a.threshold);
        let disp = StageDisposition::SkippedAllVetted;
        return Some(AdjudicationOutcome::Completed {
            caseload: caseload
                .clone()
                .with_verdict(fold_vetted_to_verdict(vetting, audit_threshold)),
            dispositions: AdjudicationDispositions {
                configure: presence_disp(caseload.config.is_some(), disp),
                docket: presence_disp(caseload.docket.is_some(), disp),
                admit: presence_disp(caseload.evidence.is_some(), disp),
                dismiss: presence_disp(caseload.dismissal.is_some(), disp),
                vet: StageDisposition::PrePopulated,
                audit: disp,
            },
        });
    }

    if plan.target.includes_dismiss()
        && pre.evidence
        && caseload
            .evidence
            .as_ref()
            .is_some_and(|ev| ev.active_cases.is_empty())
    {
        let disp = StageDisposition::SkippedZeroEvidence;
        let mut out = caseload.clone();
        if plan.target == AdjudicationTarget::Dismiss {
            out = out.with_dismissal(CaseloadDismissal::default());
        } else if plan.target == AdjudicationTarget::Vet {
            out = out
                .with_dismissal(CaseloadDismissal::default())
                .with_vetting(CaseloadVetting::default());
        } else if plan.target == AdjudicationTarget::Audit {
            out = out.with_verdict(CaseloadVerdict::default());
        }
        return Some(AdjudicationOutcome::Completed {
            caseload: out,
            dispositions: AdjudicationDispositions {
                configure: presence_disp(caseload.config.is_some(), disp),
                docket: presence_disp(caseload.docket.is_some(), disp),
                admit: StageDisposition::PrePopulated,
                dismiss: disp,
                vet: disp,
                audit: disp,
            },
        });
    }

    if plan.target.includes_admit()
        && !pre.evidence
        && pre.docket
        && caseload
            .docket
            .as_ref()
            .is_some_and(|d| d.active_docket.is_empty())
    {
        let disp = StageDisposition::SkippedEmptyDocket;
        let mut out = caseload.clone().with_evidence(CaseloadEvidence::default());
        if plan.target == AdjudicationTarget::Dismiss {
            out = out.with_dismissal(CaseloadDismissal::default());
        } else if plan.target == AdjudicationTarget::Vet {
            out = out
                .with_dismissal(CaseloadDismissal::default())
                .with_vetting(CaseloadVetting::default());
        } else if plan.target == AdjudicationTarget::Audit {
            out = out.with_verdict(CaseloadVerdict::default());
        }
        return Some(AdjudicationOutcome::Completed {
            caseload: out,
            dispositions: AdjudicationDispositions {
                configure: presence_disp(caseload.config.is_some(), disp),
                docket: StageDisposition::PrePopulated,
                admit: disp,
                dismiss: disp,
                vet: disp,
                audit: disp,
            },
        });
    }

    None
}

const fn presence_disp(present: bool, fallback: StageDisposition) -> StageDisposition {
    if present {
        StageDisposition::PrePopulated
    } else {
        fallback
    }
}

pub(super) fn has_escalated_cases(caseload: &Caseload) -> bool {
    caseload
        .dismissal
        .as_ref()
        .is_some_and(|dm| !dm.escalated_cases.is_empty())
}

fn run_configure_or_skip(
    configure_options: &ConfigureOptions,
    caseload: Caseload,
    on_missing: OnMissingCredentials,
    telemetry: &TelemetrySession<'_>,
) -> Result<Result<Caseload, AdjudicationOutcome>, CliError> {
    match run_environment_configure_checked(configure_options, Some(caseload.clone()), telemetry) {
        Ok(c) => Ok(Ok(c)),
        Err(ConfigureError::MissingProviderApiKey { slug })
            if on_missing == OnMissingCredentials::Skip =>
        {
            Ok(Err(AdjudicationOutcome::SkippedMissingCredentials {
                caseload,
                missing_provider_slug: slug,
            }))
        }
        Err(err) => Err(CliError::usage(err.to_string())),
    }
}

fn build_live_provider_or_skip(
    configure_options: &ConfigureOptions,
    cfg_snapshot: &CaseloadConfig,
    retry_policy: RetryPolicy,
    on_missing: OnMissingCredentials,
) -> Result<Result<MultiModelProvider, String>, CliError> {
    match resolve_provider_connections(configure_options, cfg_snapshot) {
        Ok(connections) => Ok(Ok(MultiModelProvider::from_connections(
            connections,
            retry_policy,
        ))),
        Err(ConfigureError::MissingProviderApiKey { slug })
            if on_missing == OnMissingCredentials::Skip =>
        {
            Ok(Err(slug))
        }
        Err(err) => {
            if on_missing == OnMissingCredentials::Fail {
                build_live_model_provider(configure_options, cfg_snapshot, retry_policy).map(Ok)
            } else {
                Err(CliError::usage(err.to_string()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caseload::{CaseloadDocket, CaseloadEvidence, CaseloadVetting, VerdictStatus};
    use crate::cli::args::{ProviderConfigArgs, ProviderTransportArgs};
    use crate::cli::classify::ClassifyStageArgs;
    use crate::provider::{
        DecisionRequest, DecisionResponse, GenerationRequest, GenerationResponse, ProviderError,
    };
    use std::collections::BTreeMap;

    struct NeverCalledProvider;

    impl StructuredModelProvider for NeverCalledProvider {
        fn generate_structured(
            &self,
            _request: &GenerationRequest,
        ) -> Result<GenerationResponse, ProviderError> {
            panic!("provider must not be invoked on zero-spend short-circuit");
        }

        fn evaluate_decisions(
            &self,
            _request: &DecisionRequest,
        ) -> Result<DecisionResponse, ProviderError> {
            panic!("provider must not be invoked on zero-spend short-circuit");
        }
    }

    fn base_plan<'a>(
        target: AdjudicationTarget,
        provider: &'a ProviderConfigArgs,
        transport: &'a ProviderTransportArgs,
        classify: &'a ClassifyStageArgs,
    ) -> AdjudicationPlan<'a> {
        AdjudicationPlan {
            target,
            provider,
            node_models: BTreeMap::new(),
            transport,
            diff_context: None,
            classify,
            docket: DocketStageConfig {
                threshold: 0.5,
                batch_size: None,
                concurrency: None,
                has_cli_overrides: false,
            },
            admit: Some(AdmitStageConfig {
                threshold: 0.5,
                concurrency: None,
                has_cli_overrides: false,
            }),
            dismiss: Some(DismissStageConfig {
                concurrency: None,
                has_model_override: false,
            }),
            vet: Some(VetStageConfig {
                threshold: 0.8,
                concurrency: None,
                has_cli_overrides: false,
            }),
            audit: Some(AuditStageConfig {
                threshold: 0.5,
                concurrency: None,
                on_missing_credentials: OnMissingCredentials::Fail,
            }),
        }
    }

    mod pre_populated_short_circuits {
        use super::*;

        #[test]
        fn test_pre_populated_empty_docket_short_circuits_without_credentials_or_provider_calls() {
            let provider_args = ProviderConfigArgs::default();
            let transport = ProviderTransportArgs::default();
            let classify = ClassifyStageArgs::default();
            let plan = base_plan(
                AdjudicationTarget::Audit,
                &provider_args,
                &transport,
                &classify,
            );
            let caseload = Caseload::new().with_docket(CaseloadDocket::default());
            let workspace_fixture = WorkspaceSnapshot::new();
            let mut snapshot = workspace_fixture.clone();
            let env = BTreeMap::new();
            let mock_provider = NeverCalledProvider;
            let backend = ClosureBackend::Hermetic {
                workspace: &workspace_fixture,
                provider: &mock_provider,
            };
            let telemetry = TelemetrySession::noop();
            let ctx = SchedulerContext {
                env: &env,
                stored_config: None,
                backend: &backend,
                telemetry: &telemetry,
            };

            let outcome = run_adjudication_cascade(&plan, caseload, &mut snapshot, &ctx)
                .expect("empty docket must short-circuit without credentials");
            match outcome {
                AdjudicationOutcome::Completed {
                    caseload,
                    dispositions,
                } => {
                    assert_eq!(dispositions.docket, StageDisposition::PrePopulated);
                    assert_eq!(dispositions.admit, StageDisposition::SkippedEmptyDocket);
                    assert_eq!(dispositions.audit, StageDisposition::SkippedEmptyDocket);
                    assert_eq!(
                        caseload.verdict.as_ref().map(|v| v.status),
                        Some(VerdictStatus::Pass)
                    );
                }
                AdjudicationOutcome::SkippedMissingCredentials { .. } => {
                    panic!("expected Completed short-circuit");
                }
            }
        }

        #[test]
        fn test_pre_populated_zero_evidence_short_circuits_vet_without_credentials() {
            let provider_args = ProviderConfigArgs::default();
            let transport = ProviderTransportArgs::default();
            let classify = ClassifyStageArgs::default();
            let plan = base_plan(
                AdjudicationTarget::Vet,
                &provider_args,
                &transport,
                &classify,
            );
            let caseload = Caseload::new()
                .with_docket(CaseloadDocket::default())
                .with_evidence(CaseloadEvidence::default());
            let workspace_fixture = WorkspaceSnapshot::new();
            let mut snapshot = workspace_fixture.clone();
            let env = BTreeMap::new();
            let mock_provider = NeverCalledProvider;
            let backend = ClosureBackend::Hermetic {
                workspace: &workspace_fixture,
                provider: &mock_provider,
            };
            let telemetry = TelemetrySession::noop();
            let ctx = SchedulerContext {
                env: &env,
                stored_config: None,
                backend: &backend,
                telemetry: &telemetry,
            };

            let outcome = run_adjudication_cascade(&plan, caseload, &mut snapshot, &ctx)
                .expect("zero evidence must short-circuit without credentials");
            match outcome {
                AdjudicationOutcome::Completed {
                    caseload,
                    dispositions,
                } => {
                    assert_eq!(dispositions.admit, StageDisposition::PrePopulated);
                    assert_eq!(dispositions.dismiss, StageDisposition::SkippedZeroEvidence);
                    assert_eq!(dispositions.vet, StageDisposition::SkippedZeroEvidence);
                    assert_eq!(caseload.vetting, Some(CaseloadVetting::default()));
                }
                AdjudicationOutcome::SkippedMissingCredentials { .. } => {
                    panic!("expected Completed short-circuit");
                }
            }
        }
    }
}
