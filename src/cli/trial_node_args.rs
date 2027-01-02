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

//! Closure-scoped `trial` model CLI argument group.

use crate::caseload::HeuristicNode;
use crate::cli::CliError;
use crate::cli::node_args::{insert_opt, reject_out_of_closure_model_flag};
use clap::Args;
use std::collections::BTreeMap;

/// Closure-scoped `[classify, docket, admit, dismiss, vet, trial]` model argument group for `canon-clerk trial`.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct TrialNodeModelArgs {
    /// Canonical `<provider>:<model>` override for `trial` (when omitted, falls back to `CANON_CLERK_TRIAL_MODEL`, `nodes.trial.model`, then the active provider's default discriminator).
    #[arg(
        long = "trial-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for trial (fallback env: CANON_CLERK_TRIAL_MODEL)"
    )]
    pub trial_model: Option<String>,

    /// Canonical `<provider>:<model>` override for upstream `vet` (when omitted, falls back to `CANON_CLERK_VET_MODEL`, `nodes.vet.model`, then the active provider's default discriminator).
    #[arg(
        long = "vet-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for upstream vet (fallback env: CANON_CLERK_VET_MODEL)"
    )]
    pub vet_model: Option<String>,

    /// Canonical `<provider>:<model>` override for upstream `dismiss` (when omitted, falls back to `CANON_CLERK_DISMISS_MODEL`, `nodes.dismiss.model`, then the active provider's default discriminator).
    #[arg(
        long = "dismiss-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for upstream dismiss (fallback env: CANON_CLERK_DISMISS_MODEL)"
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

    /// Hidden out-of-closure captures (no-op when omitted; fail with exit `2` when supplied).
    #[arg(long = "screen-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_screen_model: Option<String>,
    #[arg(long = "apprise-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_apprise_model: Option<String>,
    #[arg(long = "advise-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_advise_model: Option<String>,
    #[arg(long = "audit-model", hide = true, allow_hyphen_values = true)]
    pub(crate) rejected_audit_model: Option<String>,
}

impl TrialNodeModelArgs {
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
            ("--audit-model", &self.rejected_audit_model),
        ] {
            reject_out_of_closure_model_flag(
                flag,
                val,
                "trial",
                "`--trial-model`, `--vet-model`, `--dismiss-model`, `--admit-model`, or `--docket-model`",
            )?;
        }
        let mut map = BTreeMap::new();
        insert_opt(&mut map, HeuristicNode::Classify, &self.classify_model);
        insert_opt(&mut map, HeuristicNode::Docket, &self.docket_model);
        insert_opt(&mut map, HeuristicNode::Admit, &self.admit_model);
        insert_opt(&mut map, HeuristicNode::Dismiss, &self.dismiss_model);
        insert_opt(&mut map, HeuristicNode::Vet, &self.vet_model);
        insert_opt(&mut map, HeuristicNode::Trial, &self.trial_model);
        Ok(map)
    }

    /// Returns `true` when any closure `--<node>-model` flag was explicitly supplied.
    pub fn has_overrides(&self) -> bool {
        self.classify_model.is_some()
            || self.docket_model.is_some()
            || self.admit_model.is_some()
            || self.dismiss_model.is_some()
            || self.vet_model.is_some()
            || self.trial_model.is_some()
    }
}
