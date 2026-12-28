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

//! Closure-scoped `--<node>-model` CLI argument groups for `docket`, `admit`, and `dismiss`.

use crate::caseload::HeuristicNode;
use crate::cli::CliError;
use crate::cli::node_args::{insert_opt, reject_out_of_closure_model_flag};
use clap::Args;
use std::collections::BTreeMap;

/// Closure-scoped `[classify, docket]` model argument group for `canon-clerk docket`.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct DocketNodeModelArgs {
    /// Canonical `<provider>:<model>` override for `docket` (when omitted, falls back to `CANON_CLERK_DOCKET_MODEL`, `nodes.docket.model`, then the active provider's default discriminator).
    #[arg(
        long = "docket-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for docket (fallback env: CANON_CLERK_DOCKET_MODEL)"
    )]
    pub docket_model: Option<String>,

    /// Canonical `<provider>:<model>` override for upstream `classify` (when omitted, falls back to `CANON_CLERK_CLASSIFY_MODEL`, `nodes.classify.model`, then the active provider's default discriminator).
    #[arg(
        long = "classify-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for upstream classify (fallback env: CANON_CLERK_CLASSIFY_MODEL)"
    )]
    pub classify_model: Option<String>,

    /// Hidden out-of-closure capture for `--screen-model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "screen-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_screen_model: Option<String>,
    #[arg(long = "apprise-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_apprise_model: Option<String>,
    #[arg(long = "advise-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_advise_model: Option<String>,
    #[arg(long = "admit-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_admit_model: Option<String>,
    #[arg(long = "vet-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_vet_model: Option<String>,
    #[arg(long = "audit-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_audit_model: Option<String>,
}

impl DocketNodeModelArgs {
    /// Validates closure scoping and returns the map of explicit node model overrides.
    ///
    /// # Errors
    ///
    /// Returns a usage [`CliError`] (exit code `2`) if any out-of-closure `--<node>-model` flag is supplied.
    pub fn resolve_node_models(&self) -> Result<BTreeMap<HeuristicNode, String>, CliError> {
        for (flag, val) in [
            ("--screen-model", &self.rejected_screen_model),
            ("--apprise-model", &self.rejected_apprise_model),
            ("--advise-model", &self.rejected_advise_model),
            ("--admit-model", &self.rejected_admit_model),
            ("--vet-model", &self.rejected_vet_model),
            ("--audit-model", &self.rejected_audit_model),
        ] {
            reject_out_of_closure_model_flag(
                flag,
                val,
                "docket",
                "`--docket-model <PROVIDER:MODEL>`",
            )?;
        }
        let mut map = BTreeMap::new();
        insert_opt(&mut map, HeuristicNode::Classify, &self.classify_model);
        insert_opt(&mut map, HeuristicNode::Docket, &self.docket_model);
        Ok(map)
    }

    /// Returns `true` when `--classify-model` or `--docket-model` was explicitly supplied.
    pub fn has_overrides(&self) -> bool {
        self.classify_model.is_some() || self.docket_model.is_some()
    }
}

/// Closure-scoped `[classify, docket, admit]` model argument group for `canon-clerk admit`.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct AdmitNodeModelArgs {
    /// Canonical `<provider>:<model>` override for `admit` (when omitted, falls back to `CANON_CLERK_ADMIT_MODEL`, `nodes.admit.model`, then the active provider's default discriminator).
    #[arg(
        long = "admit-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for admit (fallback env: CANON_CLERK_ADMIT_MODEL)"
    )]
    pub admit_model: Option<String>,

    /// Canonical `<provider>:<model>` override for upstream `docket` (when omitted, falls back to `CANON_CLERK_DOCKET_MODEL`, `nodes.docket.model`, then the active provider's default discriminator).
    #[arg(
        long = "docket-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for upstream docket (fallback env: CANON_CLERK_DOCKET_MODEL)"
    )]
    pub docket_model: Option<String>,

    /// Canonical `<provider>:<model>` override for upstream `classify` (when omitted, falls back to `CANON_CLERK_CLASSIFY_MODEL`, `nodes.classify.model`, then the active provider's default discriminator).
    #[arg(
        long = "classify-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for upstream classify (fallback env: CANON_CLERK_CLASSIFY_MODEL)"
    )]
    pub classify_model: Option<String>,

    /// Hidden out-of-closure capture for `--screen-model` (no-op when omitted; fails with exit `2` when supplied).
    #[arg(long = "screen-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_screen_model: Option<String>,
    #[arg(long = "apprise-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_apprise_model: Option<String>,
    #[arg(long = "advise-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_advise_model: Option<String>,
    #[arg(long = "vet-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_vet_model: Option<String>,
    #[arg(long = "audit-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_audit_model: Option<String>,
}

impl AdmitNodeModelArgs {
    /// Validates closure scoping and returns the map of explicit node model overrides.
    ///
    /// # Errors
    ///
    /// Returns a usage [`CliError`] (exit code `2`) if any out-of-closure `--<node>-model` flag is supplied.
    pub fn resolve_node_models(&self) -> Result<BTreeMap<HeuristicNode, String>, CliError> {
        for (flag, val) in [
            ("--screen-model", &self.rejected_screen_model),
            ("--apprise-model", &self.rejected_apprise_model),
            ("--advise-model", &self.rejected_advise_model),
            ("--vet-model", &self.rejected_vet_model),
            ("--audit-model", &self.rejected_audit_model),
        ] {
            reject_out_of_closure_model_flag(
                flag,
                val,
                "admit",
                "`--admit-model <PROVIDER:MODEL>` or `--docket-model <PROVIDER:MODEL>`",
            )?;
        }
        let mut map = BTreeMap::new();
        insert_opt(&mut map, HeuristicNode::Classify, &self.classify_model);
        insert_opt(&mut map, HeuristicNode::Docket, &self.docket_model);
        insert_opt(&mut map, HeuristicNode::Admit, &self.admit_model);
        Ok(map)
    }

    /// Returns `true` when `--classify-model`, `--docket-model`, or `--admit-model` was explicitly supplied.
    pub fn has_overrides(&self) -> bool {
        self.classify_model.is_some() || self.docket_model.is_some() || self.admit_model.is_some()
    }
}

/// Closure-scoped `[classify, docket, admit, dismiss]` model argument group for `canon-clerk dismiss`.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct DismissNodeModelArgs {
    /// Canonical `<provider>:<model>` override for `dismiss` (when omitted, falls back to `CANON_CLERK_DISMISS_MODEL`, `nodes.dismiss.model`, then the active provider's default discriminator).
    #[arg(
        long = "dismiss-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for dismiss (fallback env: CANON_CLERK_DISMISS_MODEL)"
    )]
    pub dismiss_model: Option<String>,

    /// Canonical `<provider>:<model>` override for upstream `admit` (when omitted, falls back to `CANON_CLERK_ADMIT_MODEL`, `nodes.admit.model`, then the active provider's default discriminator).
    #[arg(
        long = "admit-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for upstream admit (fallback env: CANON_CLERK_ADMIT_MODEL)"
    )]
    pub admit_model: Option<String>,

    /// Canonical `<provider>:<model>` override for upstream `docket` (when omitted, falls back to `CANON_CLERK_DOCKET_MODEL`, `nodes.docket.model`, then the active provider's default discriminator).
    #[arg(
        long = "docket-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for upstream docket (fallback env: CANON_CLERK_DOCKET_MODEL)"
    )]
    pub docket_model: Option<String>,

    /// Canonical `<provider>:<model>` override for upstream `classify` (when omitted, falls back to `CANON_CLERK_CLASSIFY_MODEL`, `nodes.classify.model`, then the active provider's default discriminator).
    #[arg(
        long = "classify-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for upstream classify (fallback env: CANON_CLERK_CLASSIFY_MODEL)"
    )]
    pub classify_model: Option<String>,

    #[arg(long = "screen-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_screen_model: Option<String>,
    #[arg(long = "apprise-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_apprise_model: Option<String>,
    #[arg(long = "advise-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_advise_model: Option<String>,
    #[arg(long = "vet-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_vet_model: Option<String>,
    #[arg(long = "audit-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_audit_model: Option<String>,
}

impl DismissNodeModelArgs {
    /// Validates closure scoping and returns the map of explicit node model overrides.
    ///
    /// # Errors
    ///
    /// Returns a usage [`CliError`] (exit code `2`) if any out-of-closure `--<node>-model` flag is supplied.
    pub fn resolve_node_models(&self) -> Result<BTreeMap<HeuristicNode, String>, CliError> {
        for (flag, val) in [
            ("--screen-model", &self.rejected_screen_model),
            ("--apprise-model", &self.rejected_apprise_model),
            ("--advise-model", &self.rejected_advise_model),
            ("--vet-model", &self.rejected_vet_model),
            ("--audit-model", &self.rejected_audit_model),
        ] {
            reject_out_of_closure_model_flag(
                flag,
                val,
                "dismiss",
                "`--dismiss-model <PROVIDER:MODEL>`, `--admit-model <PROVIDER:MODEL>`, or `--docket-model <PROVIDER:MODEL>`",
            )?;
        }
        let mut map = BTreeMap::new();
        insert_opt(&mut map, HeuristicNode::Classify, &self.classify_model);
        insert_opt(&mut map, HeuristicNode::Docket, &self.docket_model);
        insert_opt(&mut map, HeuristicNode::Admit, &self.admit_model);
        insert_opt(&mut map, HeuristicNode::Dismiss, &self.dismiss_model);
        Ok(map)
    }

    /// Returns `true` when any closure `--<node>-model` flag was explicitly supplied.
    pub fn has_overrides(&self) -> bool {
        self.classify_model.is_some()
            || self.docket_model.is_some()
            || self.admit_model.is_some()
            || self.dismiss_model.is_some()
    }
}
