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

//! Closure-scoped `--<node>-model` CLI argument groups for the Advisory Track (`screen`, `apprise`, and `advise`).

use crate::caseload::HeuristicNode;
use crate::cli::CliError;
use crate::cli::node_args::{insert_opt, reject_out_of_closure_model_flag};
use clap::Args;
use std::collections::BTreeMap;

/// Closure-scoped `--screen-model` argument group for `canon-clerk screen`.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct ScreenNodeModelArgs {
    /// Canonical `<provider>:<model>` override for `screen` (when omitted, falls back to `CANON_CLERK_SCREEN_MODEL`, `nodes.screen.model`, then the active provider's default discriminator).
    #[arg(
        long = "screen-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for screen (fallback env: CANON_CLERK_SCREEN_MODEL)"
    )]
    pub screen_model: Option<String>,

    /// Hidden out-of-closure capture for `--apprise-model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "apprise-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_apprise_model: Option<String>,
    /// Hidden out-of-closure capture for `--advise-model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "advise-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_advise_model: Option<String>,
    /// Hidden out-of-closure capture for `--classify-model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "classify-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_classify_model: Option<String>,
    /// Hidden out-of-closure capture for `--docket-model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "docket-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_docket_model: Option<String>,
    /// Hidden out-of-closure capture for `--admit-model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "admit-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_admit_model: Option<String>,
    /// Hidden out-of-closure capture for `--vet-model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "vet-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_vet_model: Option<String>,
    /// Hidden out-of-closure capture for `--audit-model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "audit-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_audit_model: Option<String>,
}

impl ScreenNodeModelArgs {
    /// Validates closure scoping and returns the map of explicit node model overrides.
    ///
    /// # Errors
    ///
    /// Returns a usage [`CliError`] (exit code `2`) if any out-of-closure `--<node>-model` flag
    /// (`--apprise-model`, `--advise-model`, `--classify-model`, `--docket-model`, `--admit-model`, `--vet-model`, or `--audit-model`)
    /// is supplied.
    pub fn resolve_node_models(&self) -> Result<BTreeMap<HeuristicNode, String>, CliError> {
        for (flag, val) in [
            ("--apprise-model", &self.rejected_apprise_model),
            ("--advise-model", &self.rejected_advise_model),
            ("--classify-model", &self.rejected_classify_model),
            ("--docket-model", &self.rejected_docket_model),
            ("--admit-model", &self.rejected_admit_model),
            ("--vet-model", &self.rejected_vet_model),
            ("--audit-model", &self.rejected_audit_model),
        ] {
            reject_out_of_closure_model_flag(
                flag,
                val,
                "screen",
                "`--screen-model <PROVIDER:MODEL>`",
            )?;
        }
        let mut map = BTreeMap::new();
        insert_opt(&mut map, HeuristicNode::Screen, &self.screen_model);
        Ok(map)
    }

    /// Returns `true` when `--screen-model` was explicitly supplied.
    pub fn has_overrides(&self) -> bool {
        self.screen_model.is_some()
    }
}

/// Closure-scoped `[screen, apprise]` model argument group for `canon-clerk apprise`.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct AppriseNodeModelArgs {
    /// Canonical `<provider>:<model>` override for upstream `screen` (when omitted, falls back to `CANON_CLERK_SCREEN_MODEL`, `nodes.screen.model`, then the active provider's default discriminator).
    #[arg(
        long = "screen-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for upstream screen (fallback env: CANON_CLERK_SCREEN_MODEL)"
    )]
    pub screen_model: Option<String>,

    /// Canonical `<provider>:<model>` override for `apprise` (when omitted, falls back to `CANON_CLERK_APPRISE_MODEL`, `nodes.apprise.model`, then the active provider's default discriminator).
    #[arg(
        long = "apprise-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for apprise (fallback env: CANON_CLERK_APPRISE_MODEL)"
    )]
    pub apprise_model: Option<String>,

    /// Hidden out-of-closure capture for `--advise-model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "advise-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_advise_model: Option<String>,
    /// Hidden out-of-closure capture for `--classify-model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "classify-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_classify_model: Option<String>,
    /// Hidden out-of-closure capture for `--docket-model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "docket-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_docket_model: Option<String>,
    /// Hidden out-of-closure capture for `--admit-model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "admit-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_admit_model: Option<String>,
    /// Hidden out-of-closure capture for `--vet-model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "vet-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_vet_model: Option<String>,
    /// Hidden out-of-closure capture for `--audit-model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "audit-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_audit_model: Option<String>,
}

impl AppriseNodeModelArgs {
    /// Validates closure scoping and returns the map of explicit node model overrides.
    ///
    /// # Errors
    ///
    /// Returns a usage [`CliError`] (exit code `2`) if any out-of-closure `--<node>-model` flag
    /// (`--advise-model`, `--classify-model`, `--docket-model`, `--admit-model`, `--vet-model`, or `--audit-model`) is supplied.
    pub fn resolve_node_models(&self) -> Result<BTreeMap<HeuristicNode, String>, CliError> {
        for (flag, val) in [
            ("--advise-model", &self.rejected_advise_model),
            ("--classify-model", &self.rejected_classify_model),
            ("--docket-model", &self.rejected_docket_model),
            ("--admit-model", &self.rejected_admit_model),
            ("--vet-model", &self.rejected_vet_model),
            ("--audit-model", &self.rejected_audit_model),
        ] {
            reject_out_of_closure_model_flag(
                flag,
                val,
                "apprise",
                "`--apprise-model <PROVIDER:MODEL>` or `--screen-model <PROVIDER:MODEL>`",
            )?;
        }
        let mut map = BTreeMap::new();
        insert_opt(&mut map, HeuristicNode::Screen, &self.screen_model);
        insert_opt(&mut map, HeuristicNode::Apprise, &self.apprise_model);
        Ok(map)
    }

    /// Returns `true` when `--screen-model` or `--apprise-model` was explicitly supplied.
    pub fn has_overrides(&self) -> bool {
        self.screen_model.is_some() || self.apprise_model.is_some()
    }
}

/// Closure-scoped `[screen, apprise, advise]` model argument group for `canon-clerk advise`.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct AdviseNodeModelArgs {
    /// Canonical `<provider>:<model>` override for upstream `screen` (when omitted, falls back to `CANON_CLERK_SCREEN_MODEL`, `nodes.screen.model`, then the active provider's default discriminator).
    #[arg(
        long = "screen-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for upstream screen (fallback env: CANON_CLERK_SCREEN_MODEL)"
    )]
    pub screen_model: Option<String>,

    /// Canonical `<provider>:<model>` override for upstream `apprise` (when omitted, falls back to `CANON_CLERK_APPRISE_MODEL`, `nodes.apprise.model`, then the active provider's default discriminator).
    #[arg(
        long = "apprise-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for upstream apprise (fallback env: CANON_CLERK_APPRISE_MODEL)"
    )]
    pub apprise_model: Option<String>,

    /// Canonical `<provider>:<model>` override for `advise` (when omitted, falls back to `CANON_CLERK_ADVISE_MODEL`, `nodes.advise.model`, then the active provider's default generator).
    #[arg(
        long = "advise-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for advise (fallback env: CANON_CLERK_ADVISE_MODEL)"
    )]
    pub advise_model: Option<String>,

    /// Hidden out-of-closure capture for `--classify-model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "classify-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_classify_model: Option<String>,
    /// Hidden out-of-closure capture for `--docket-model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "docket-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_docket_model: Option<String>,
    /// Hidden out-of-closure capture for `--admit-model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "admit-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_admit_model: Option<String>,
    /// Hidden out-of-closure capture for `--vet-model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "vet-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_vet_model: Option<String>,
    /// Hidden out-of-closure capture for `--audit-model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "audit-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_audit_model: Option<String>,
}

impl AdviseNodeModelArgs {
    /// Validates closure scoping and returns the map of explicit node model overrides.
    ///
    /// # Errors
    ///
    /// Returns a usage [`CliError`] (exit code `2`) if any out-of-closure `--<node>-model` flag
    /// (`--classify-model`, `--docket-model`, `--admit-model`, `--vet-model`, or `--audit-model`) is supplied.
    pub fn resolve_node_models(&self) -> Result<BTreeMap<HeuristicNode, String>, CliError> {
        for (flag, val) in [
            ("--classify-model", &self.rejected_classify_model),
            ("--docket-model", &self.rejected_docket_model),
            ("--admit-model", &self.rejected_admit_model),
            ("--vet-model", &self.rejected_vet_model),
            ("--audit-model", &self.rejected_audit_model),
        ] {
            reject_out_of_closure_model_flag(
                flag,
                val,
                "advise",
                "`--advise-model <PROVIDER:MODEL>`, `--apprise-model <PROVIDER:MODEL>`, or `--screen-model <PROVIDER:MODEL>`",
            )?;
        }
        let mut map = BTreeMap::new();
        insert_opt(&mut map, HeuristicNode::Screen, &self.screen_model);
        insert_opt(&mut map, HeuristicNode::Apprise, &self.apprise_model);
        insert_opt(&mut map, HeuristicNode::Advise, &self.advise_model);
        Ok(map)
    }

    /// Returns `true` when any closure `--<node>-model` flag was explicitly supplied, and `false` otherwise.
    pub fn has_overrides(&self) -> bool {
        self.screen_model.is_some() || self.apprise_model.is_some() || self.advise_model.is_some()
    }
}
