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

//! Stage-scoped configuration projection and option resolution for the Adjudication Track.

use super::AdjudicationTarget;
use crate::admit::AdmitOptions;
use crate::audit::AuditOptions;
use crate::caseload::{
    CaseloadConfig, DEFAULT_GOOGLE_DISCRIMINATOR_MODEL, DEFAULT_GOOGLE_GENERATOR_MODEL,
    HeuristicNode, TrialThresholdBand,
};
use crate::cli::CliError;
use crate::cli::admit::guards::resolve_admit_concurrency;
use crate::cli::args::{DiffContextArgs, ProviderConfigArgs, ProviderTransportArgs};
use crate::cli::audit::OnMissingCredentials;
use crate::cli::audit::guards::resolve_audit_concurrency;
use crate::cli::classify::ClassifyStageArgs;
use crate::cli::dismiss::resolve_dismiss_concurrency;
use crate::cli::docket::guards::{resolve_docket_batch_size, resolve_docket_concurrency};
use crate::cli::trial::guards::resolve_trial_concurrency;
use crate::cli::vet::guards::resolve_vet_concurrency;
use crate::configure::StoredConfig;
use crate::dismiss::DismissOptions;
use crate::docket::DocketOptions;
use crate::provider::default_timeout_for_model;
use crate::trial::TrialOptions;
use crate::vet::VetOptions;
use std::collections::BTreeMap;
use std::time::Duration;

/// Narrow `docket` stage configuration projected from subcommand CLI arguments.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DocketStageConfig {
    pub(crate) threshold: f64,
    pub(crate) batch_size: Option<usize>,
    pub(crate) concurrency: Option<usize>,
    pub(crate) has_cli_overrides: bool,
}

/// Narrow `admit` stage configuration projected from subcommand CLI arguments.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AdmitStageConfig {
    pub(crate) threshold: f64,
    pub(crate) concurrency: Option<usize>,
    pub(crate) has_cli_overrides: bool,
}

/// Narrow `dismiss` stage configuration projected from subcommand CLI arguments.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DismissStageConfig {
    pub(crate) concurrency: Option<usize>,
    pub(crate) has_model_override: bool,
}

/// Narrow `vet` stage configuration projected from subcommand CLI arguments.
#[derive(Debug, Clone, Copy)]
pub(crate) struct VetStageConfig {
    pub(crate) threshold: f64,
    pub(crate) concurrency: Option<usize>,
    pub(crate) has_cli_overrides: bool,
}

/// Narrow `trial` stage configuration projected from subcommand CLI arguments.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TrialStageConfig {
    pub(crate) thresholds: TrialThresholdBand,
    pub(crate) concurrency: Option<usize>,
    pub(crate) has_cli_overrides: bool,
}

/// Narrow `audit` stage configuration projected from subcommand CLI arguments.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AuditStageConfig {
    pub(crate) threshold: f64,
    pub(crate) concurrency: Option<usize>,
    pub(crate) on_missing_credentials: OnMissingCredentials,
}

/// Statically typed, narrow execution plan projected by an Adjudication subcommand.
pub(crate) struct AdjudicationPlan<'a> {
    pub(crate) target: AdjudicationTarget,
    pub(crate) provider: &'a ProviderConfigArgs,
    pub(crate) node_models: BTreeMap<HeuristicNode, String>,
    pub(crate) transport: &'a ProviderTransportArgs,
    pub(crate) diff_context: Option<&'a DiffContextArgs>,
    pub(crate) classify: &'a ClassifyStageArgs,
    pub(crate) docket: DocketStageConfig,
    pub(crate) admit: Option<AdmitStageConfig>,
    pub(crate) dismiss: Option<DismissStageConfig>,
    pub(crate) vet: Option<VetStageConfig>,
    pub(crate) trial: Option<TrialStageConfig>,
    pub(crate) audit: Option<AuditStageConfig>,
}

pub(super) struct ResolvedAdjudicationOptions {
    pub(super) docket: DocketOptions,
    pub(super) admit: Option<AdmitOptions>,
    pub(super) dismiss: Option<DismissOptions>,
    pub(super) vet: Option<VetOptions>,
    pub(super) trial: Option<TrialOptions>,
    pub(super) audit: Option<AuditOptions>,
}

pub(super) fn resolve_stage_options(
    plan: &AdjudicationPlan<'_>,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
    cfg_snapshot: &CaseloadConfig,
    explicit_timeout: Option<Duration>,
) -> Result<ResolvedAdjudicationOptions, CliError> {
    let diff_head_lines = match plan.diff_context {
        Some(dc) => dc.resolve_diff_head_lines(env, stored)?,
        None => crate::DEFAULT_DIFF_HEAD_LINES,
    };

    let docket_model = cfg_snapshot
        .model_for(HeuristicNode::Docket)
        .unwrap_or(DEFAULT_GOOGLE_DISCRIMINATOR_MODEL);
    let docket = DocketOptions {
        model: docket_model.to_string(),
        threshold: plan.docket.threshold,
        timeout: explicit_timeout.unwrap_or_else(|| default_timeout_for_model(docket_model)),
        max_canons_per_call: resolve_docket_batch_size(plan.docket.batch_size, env, stored)?,
        max_concurrent_calls: resolve_docket_concurrency(plan.docket.concurrency, env, stored)?,
    };

    let admit = match plan.admit {
        Some(cfg) => {
            let model = cfg_snapshot
                .model_for(HeuristicNode::Admit)
                .unwrap_or(DEFAULT_GOOGLE_DISCRIMINATOR_MODEL);
            Some(AdmitOptions {
                model: model.to_string(),
                threshold: cfg.threshold,
                timeout: explicit_timeout.unwrap_or_else(|| default_timeout_for_model(model)),
                max_concurrent_calls: resolve_admit_concurrency(cfg.concurrency, env, stored)?,
                diff_head_lines,
            })
        }
        None => None,
    };

    let dismiss = match plan.dismiss {
        Some(cfg) => {
            let model = cfg_snapshot
                .model_for(HeuristicNode::Dismiss)
                .unwrap_or(DEFAULT_GOOGLE_DISCRIMINATOR_MODEL);
            Some(DismissOptions {
                model: model.to_string(),
                timeout: explicit_timeout.unwrap_or_else(|| default_timeout_for_model(model)),
                max_concurrent_calls: resolve_dismiss_concurrency(cfg.concurrency, env, stored)?,
                diff_head_lines,
                ..DismissOptions::default()
            })
        }
        None => None,
    };

    let vet = match plan.vet {
        Some(cfg) => {
            let model = cfg_snapshot
                .model_for(HeuristicNode::Vet)
                .unwrap_or(DEFAULT_GOOGLE_DISCRIMINATOR_MODEL);
            Some(VetOptions {
                model: model.to_string(),
                threshold: cfg.threshold,
                timeout: explicit_timeout.unwrap_or_else(|| default_timeout_for_model(model)),
                max_concurrent_calls: resolve_vet_concurrency(cfg.concurrency, env, stored)?,
                diff_head_lines,
                ..VetOptions::default()
            })
        }
        None => None,
    };

    let (trial, audit) = resolve_trial_and_audit_options(
        plan,
        env,
        stored,
        cfg_snapshot,
        explicit_timeout,
        diff_head_lines,
    )?;

    Ok(ResolvedAdjudicationOptions {
        docket,
        admit,
        dismiss,
        vet,
        trial,
        audit,
    })
}

fn resolve_trial_and_audit_options(
    plan: &AdjudicationPlan<'_>,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
    cfg_snapshot: &CaseloadConfig,
    explicit_timeout: Option<Duration>,
    diff_head_lines: usize,
) -> Result<(Option<TrialOptions>, Option<AuditOptions>), CliError> {
    let trial = match plan.trial {
        Some(cfg) => {
            let model = cfg_snapshot
                .model_for(HeuristicNode::Trial)
                .unwrap_or(DEFAULT_GOOGLE_DISCRIMINATOR_MODEL);
            Some(TrialOptions {
                model: model.to_string(),
                thresholds: cfg.thresholds,
                timeout: explicit_timeout.unwrap_or_else(|| default_timeout_for_model(model)),
                max_concurrent_calls: resolve_trial_concurrency(cfg.concurrency, env, stored)?,
                diff_head_lines,
            })
        }
        None => None,
    };

    let audit = match plan.audit {
        Some(cfg) => {
            let audit_node = cfg_snapshot.node(HeuristicNode::Audit);
            let model = audit_node
                .map(|n| n.model.as_str())
                .unwrap_or(DEFAULT_GOOGLE_GENERATOR_MODEL);
            Some(AuditOptions {
                model: model.to_string(),
                threshold: cfg.threshold,
                thinking_level: audit_node.and_then(|n| n.thinking_level),
                reasoning_budget: audit_node.and_then(|n| n.reasoning_budget),
                timeout: explicit_timeout.unwrap_or_else(|| default_timeout_for_model(model)),
                max_concurrent_calls: resolve_audit_concurrency(cfg.concurrency, env, stored)?,
                diff_head_lines,
            })
        }
        None => None,
    };

    Ok((trial, audit))
}
