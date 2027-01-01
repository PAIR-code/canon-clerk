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

//! Stage-scoped configuration projection and option resolution for the Advisory Track.

use super::AdvisoryTarget;
use crate::advise::AdviseOptions;
use crate::apprise::AppriseOptions;
use crate::caseload::{
    CaseloadConfig, DEFAULT_ADVISE_THINKING_LEVEL, DEFAULT_GOOGLE_DISCRIMINATOR_MODEL,
    DEFAULT_GOOGLE_GENERATOR_MODEL, HeuristicNode,
};
use crate::cli::CliError;
use crate::cli::apprise::guards::{resolve_apprise_batch_size, resolve_apprise_concurrency};
use crate::cli::args::{ProviderConfigArgs, ProviderTransportArgs};
use crate::cli::scheduler::feeders::SurveySource;
use crate::cli::survey::SurveyPolicyArgs;
use crate::configure::StoredConfig;
use crate::screen::ScreenOptions;
use std::collections::BTreeMap;

/// Narrow `screen` stage configuration projected from subcommand CLI arguments.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ScreenStageConfig {
    pub(crate) threshold: f64,
    pub(crate) has_cli_overrides: bool,
}

/// Narrow `apprise` stage configuration projected from subcommand CLI arguments.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AppriseStageConfig {
    pub(crate) threshold: f64,
    pub(crate) batch_size: Option<usize>,
    pub(crate) concurrency: Option<usize>,
    pub(crate) has_cli_overrides: bool,
}

/// Statically typed, narrow execution plan projected by an Advisory subcommand.
pub(crate) struct AdvisoryPlan<'a> {
    pub(crate) target: AdvisoryTarget,
    pub(crate) survey: &'a SurveyPolicyArgs,
    pub(crate) survey_source: SurveySource<'a>,
    pub(crate) provider: &'a ProviderConfigArgs,
    pub(crate) node_models: BTreeMap<HeuristicNode, String>,
    pub(crate) transport: &'a ProviderTransportArgs,
    pub(crate) screen: ScreenStageConfig,
    pub(crate) apprise: Option<AppriseStageConfig>,
}

pub(super) struct ResolvedAdvisoryOptions {
    pub(super) screen: ScreenOptions,
    pub(super) apprise: Option<AppriseOptions>,
    pub(super) advise: Option<AdviseOptions>,
}

pub(super) fn resolve_stage_options(
    plan: &AdvisoryPlan<'_>,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
    cfg_snapshot: &CaseloadConfig,
) -> Result<ResolvedAdvisoryOptions, CliError> {
    let screen_model = cfg_snapshot
        .model_for(HeuristicNode::Screen)
        .unwrap_or(DEFAULT_GOOGLE_DISCRIMINATOR_MODEL);
    let screen_timeout = plan
        .transport
        .resolve_timeout_for_model(env, stored, screen_model)?;
    let screen = ScreenOptions {
        model: screen_model.to_string(),
        threshold: plan.screen.threshold,
        timeout: screen_timeout,
    };

    let apprise = if let Some(apprise_cfg) = plan.apprise {
        let apprise_model = cfg_snapshot
            .model_for(HeuristicNode::Apprise)
            .unwrap_or(DEFAULT_GOOGLE_DISCRIMINATOR_MODEL);
        let timeout = plan
            .transport
            .resolve_timeout_for_model(env, stored, apprise_model)?;
        let max_canons_per_call = resolve_apprise_batch_size(apprise_cfg.batch_size, env, stored)?;
        let max_concurrent_calls =
            resolve_apprise_concurrency(apprise_cfg.concurrency, env, stored)?;
        Some(AppriseOptions {
            model: apprise_model.to_string(),
            threshold: apprise_cfg.threshold,
            timeout,
            max_canons_per_call,
            max_concurrent_calls,
        })
    } else {
        None
    };

    let advise = if plan.target.includes_advise() {
        let advise_node = cfg_snapshot.node(HeuristicNode::Advise);
        let advise_model = advise_node
            .map(|n| n.model.as_str())
            .unwrap_or(DEFAULT_GOOGLE_GENERATOR_MODEL);
        let (thinking_level, reasoning_budget) = advise_node
            .map_or((Some(DEFAULT_ADVISE_THINKING_LEVEL), None), |n| {
                n.effective_advise_thinking()
            });
        let timeout = plan
            .transport
            .resolve_timeout_for_model(env, stored, advise_model)?;
        Some(AdviseOptions {
            model: advise_model.to_string(),
            thinking_level,
            reasoning_budget,
            timeout,
        })
    } else {
        None
    };

    Ok(ResolvedAdvisoryOptions {
        screen,
        apprise,
        advise,
    })
}
