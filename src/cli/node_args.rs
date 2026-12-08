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

//! Closure-scoped `--<node>-model` CLI argument groups and unqualified/retired flag guards (`scheduling.md` §4).

use crate::caseload::HeuristicNode;
use crate::cli::CliError;
use clap::Args;
use std::collections::BTreeMap;

/// Full 6-node `--<node>-model` argument group for `configure`, `probe`, and `consistency_bench`.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct AllNodeModelArgs {
    /// Canonical `<provider>:<model>` override for `classify` (env: `CANON_CLERK_CLASSIFY_MODEL`).
    #[arg(
        long = "classify-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for classify (fallback env: CANON_CLERK_CLASSIFY_MODEL)"
    )]
    pub classify_model: Option<String>,

    /// Canonical `<provider>:<model>` override for `apprise` (env: `CANON_CLERK_APPRISE_MODEL`).
    #[arg(
        long = "apprise-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for apprise (fallback env: CANON_CLERK_APPRISE_MODEL)"
    )]
    pub apprise_model: Option<String>,

    /// Canonical `<provider>:<model>` override for `docket` (env: `CANON_CLERK_DOCKET_MODEL`).
    #[arg(
        long = "docket-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for docket (fallback env: CANON_CLERK_DOCKET_MODEL)"
    )]
    pub docket_model: Option<String>,

    /// Canonical `<provider>:<model>` override for `admit` (env: `CANON_CLERK_ADMIT_MODEL`).
    #[arg(
        long = "admit-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for admit (fallback env: CANON_CLERK_ADMIT_MODEL)"
    )]
    pub admit_model: Option<String>,

    /// Canonical `<provider>:<model>` override for `vet` (env: `CANON_CLERK_VET_MODEL`).
    #[arg(
        long = "vet-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for vet (fallback env: CANON_CLERK_VET_MODEL)"
    )]
    pub vet_model: Option<String>,

    /// Canonical `<provider>:<model>` override for `audit` (env: `CANON_CLERK_AUDIT_MODEL`).
    #[arg(
        long = "audit-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for audit (fallback env: CANON_CLERK_AUDIT_MODEL)"
    )]
    pub audit_model: Option<String>,
}

impl AllNodeModelArgs {
    /// Collects all explicitly provided `--<node>-model` CLI flags into a canonical [`BTreeMap`].
    pub fn to_node_map(&self) -> BTreeMap<HeuristicNode, String> {
        let mut map = BTreeMap::new();
        insert_opt(&mut map, HeuristicNode::Classify, &self.classify_model);
        insert_opt(&mut map, HeuristicNode::Apprise, &self.apprise_model);
        insert_opt(&mut map, HeuristicNode::Docket, &self.docket_model);
        insert_opt(&mut map, HeuristicNode::Admit, &self.admit_model);
        insert_opt(&mut map, HeuristicNode::Vet, &self.vet_model);
        insert_opt(&mut map, HeuristicNode::Audit, &self.audit_model);
        map
    }

    /// Returns `true` when at least one `--<node>-model` flag was supplied.
    pub fn has_overrides(&self) -> bool {
        self.classify_model.is_some()
            || self.apprise_model.is_some()
            || self.docket_model.is_some()
            || self.admit_model.is_some()
            || self.vet_model.is_some()
            || self.audit_model.is_some()
    }
}

/// Closure-scoped `--classify-model` argument group for `canon-clerk classify`.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct ClassifyNodeModelArgs {
    /// Canonical `<provider>:<model>` override for `classify` (env: `CANON_CLERK_CLASSIFY_MODEL`).
    #[arg(
        long = "classify-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for classify (fallback env: CANON_CLERK_CLASSIFY_MODEL)"
    )]
    pub classify_model: Option<String>,

    #[arg(long = "apprise-model", hide = true, allow_hyphen_values = true)]
    pub rejected_apprise_model: Option<String>,
    #[arg(long = "docket-model", hide = true, allow_hyphen_values = true)]
    pub rejected_docket_model: Option<String>,
    #[arg(long = "admit-model", hide = true, allow_hyphen_values = true)]
    pub rejected_admit_model: Option<String>,
    #[arg(long = "vet-model", hide = true, allow_hyphen_values = true)]
    pub rejected_vet_model: Option<String>,
    #[arg(long = "audit-model", hide = true, allow_hyphen_values = true)]
    pub rejected_audit_model: Option<String>,
}

impl ClassifyNodeModelArgs {
    /// Validates closure scoping and returns the map of explicit node model overrides.
    pub fn resolve_node_models(&self) -> Result<BTreeMap<HeuristicNode, String>, CliError> {
        for (flag, val) in [
            ("--apprise-model", &self.rejected_apprise_model),
            ("--docket-model", &self.rejected_docket_model),
            ("--admit-model", &self.rejected_admit_model),
            ("--vet-model", &self.rejected_vet_model),
            ("--audit-model", &self.rejected_audit_model),
        ] {
            reject_out_of_closure_model_flag(
                flag,
                val,
                "classify",
                "`--classify-model <PROVIDER:MODEL>`",
            )?;
        }
        let mut map = BTreeMap::new();
        insert_opt(&mut map, HeuristicNode::Classify, &self.classify_model);
        Ok(map)
    }

    /// Returns `true` when `--classify-model` was explicitly supplied.
    pub fn has_overrides(&self) -> bool {
        self.classify_model.is_some()
    }
}

/// Closure-scoped `[classify, apprise]` model argument group for `canon-clerk apprise`.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct AppriseNodeModelArgs {
    /// Canonical `<provider>:<model>` override for upstream `classify` (env: `CANON_CLERK_CLASSIFY_MODEL`).
    #[arg(
        long = "classify-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for upstream classify (fallback env: CANON_CLERK_CLASSIFY_MODEL)"
    )]
    pub classify_model: Option<String>,

    /// Canonical `<provider>:<model>` override for `apprise` (env: `CANON_CLERK_APPRISE_MODEL`).
    #[arg(
        long = "apprise-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for apprise (fallback env: CANON_CLERK_APPRISE_MODEL)"
    )]
    pub apprise_model: Option<String>,

    #[arg(long = "docket-model", hide = true, allow_hyphen_values = true)]
    pub rejected_docket_model: Option<String>,
    #[arg(long = "admit-model", hide = true, allow_hyphen_values = true)]
    pub rejected_admit_model: Option<String>,
    #[arg(long = "vet-model", hide = true, allow_hyphen_values = true)]
    pub rejected_vet_model: Option<String>,
    #[arg(long = "audit-model", hide = true, allow_hyphen_values = true)]
    pub rejected_audit_model: Option<String>,
}

impl AppriseNodeModelArgs {
    /// Validates closure scoping and returns the map of explicit node model overrides.
    pub fn resolve_node_models(&self) -> Result<BTreeMap<HeuristicNode, String>, CliError> {
        for (flag, val) in [
            ("--docket-model", &self.rejected_docket_model),
            ("--admit-model", &self.rejected_admit_model),
            ("--vet-model", &self.rejected_vet_model),
            ("--audit-model", &self.rejected_audit_model),
        ] {
            reject_out_of_closure_model_flag(
                flag,
                val,
                "apprise",
                "`--apprise-model <PROVIDER:MODEL>` or `--classify-model <PROVIDER:MODEL>`",
            )?;
        }
        let mut map = BTreeMap::new();
        insert_opt(&mut map, HeuristicNode::Classify, &self.classify_model);
        insert_opt(&mut map, HeuristicNode::Apprise, &self.apprise_model);
        Ok(map)
    }

    /// Returns `true` when `--classify-model` or `--apprise-model` was explicitly supplied.
    pub fn has_overrides(&self) -> bool {
        self.classify_model.is_some() || self.apprise_model.is_some()
    }
}

/// Closure-scoped `--docket-model` argument group for `canon-clerk docket`.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct DocketNodeModelArgs {
    /// Canonical `<provider>:<model>` override for `docket` (env: `CANON_CLERK_DOCKET_MODEL`).
    #[arg(
        long = "docket-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for docket (fallback env: CANON_CLERK_DOCKET_MODEL)"
    )]
    pub docket_model: Option<String>,

    #[arg(long = "classify-model", hide = true, allow_hyphen_values = true)]
    pub rejected_classify_model: Option<String>,
    #[arg(long = "apprise-model", hide = true, allow_hyphen_values = true)]
    pub rejected_apprise_model: Option<String>,
    #[arg(long = "admit-model", hide = true, allow_hyphen_values = true)]
    pub rejected_admit_model: Option<String>,
    #[arg(long = "vet-model", hide = true, allow_hyphen_values = true)]
    pub rejected_vet_model: Option<String>,
    #[arg(long = "audit-model", hide = true, allow_hyphen_values = true)]
    pub rejected_audit_model: Option<String>,
}

impl DocketNodeModelArgs {
    /// Validates closure scoping and returns the map of explicit node model overrides.
    pub fn resolve_node_models(&self) -> Result<BTreeMap<HeuristicNode, String>, CliError> {
        for (flag, val) in [
            ("--classify-model", &self.rejected_classify_model),
            ("--apprise-model", &self.rejected_apprise_model),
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
        insert_opt(&mut map, HeuristicNode::Docket, &self.docket_model);
        Ok(map)
    }

    /// Returns `true` when `--docket-model` was explicitly supplied.
    pub fn has_overrides(&self) -> bool {
        self.docket_model.is_some()
    }
}

/// Closure-scoped `[docket, admit]` model argument group for `canon-clerk admit`.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct AdmitNodeModelArgs {
    /// Canonical `<provider>:<model>` override for `admit` (env: `CANON_CLERK_ADMIT_MODEL`).
    #[arg(
        long = "admit-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for admit (fallback env: CANON_CLERK_ADMIT_MODEL)"
    )]
    pub admit_model: Option<String>,

    /// Canonical `<provider>:<model>` override for upstream `docket` (env: `CANON_CLERK_DOCKET_MODEL`).
    #[arg(
        long = "docket-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for upstream docket (fallback env: CANON_CLERK_DOCKET_MODEL)"
    )]
    pub docket_model: Option<String>,

    #[arg(long = "classify-model", hide = true, allow_hyphen_values = true)]
    pub rejected_classify_model: Option<String>,
    #[arg(long = "apprise-model", hide = true, allow_hyphen_values = true)]
    pub rejected_apprise_model: Option<String>,
    #[arg(long = "vet-model", hide = true, allow_hyphen_values = true)]
    pub rejected_vet_model: Option<String>,
    #[arg(long = "audit-model", hide = true, allow_hyphen_values = true)]
    pub rejected_audit_model: Option<String>,
}

impl AdmitNodeModelArgs {
    /// Validates closure scoping and returns the map of explicit node model overrides.
    pub fn resolve_node_models(&self) -> Result<BTreeMap<HeuristicNode, String>, CliError> {
        for (flag, val) in [
            ("--classify-model", &self.rejected_classify_model),
            ("--apprise-model", &self.rejected_apprise_model),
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
        insert_opt(&mut map, HeuristicNode::Docket, &self.docket_model);
        insert_opt(&mut map, HeuristicNode::Admit, &self.admit_model);
        Ok(map)
    }

    /// Returns `true` when `--docket-model` or `--admit-model` was explicitly supplied.
    pub fn has_overrides(&self) -> bool {
        self.docket_model.is_some() || self.admit_model.is_some()
    }
}

/// Closure-scoped `[docket, admit, vet]` model argument group for `canon-clerk vet`.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct VetNodeModelArgs {
    /// Canonical `<provider>:<model>` override for `vet` (env: `CANON_CLERK_VET_MODEL`).
    #[arg(
        long = "vet-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for vet (fallback env: CANON_CLERK_VET_MODEL)"
    )]
    pub vet_model: Option<String>,

    /// Canonical `<provider>:<model>` override for upstream `admit` (env: `CANON_CLERK_ADMIT_MODEL`).
    #[arg(
        long = "admit-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for upstream admit (fallback env: CANON_CLERK_ADMIT_MODEL)"
    )]
    pub admit_model: Option<String>,

    /// Canonical `<provider>:<model>` override for upstream `docket` (env: `CANON_CLERK_DOCKET_MODEL`).
    #[arg(
        long = "docket-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for upstream docket (fallback env: CANON_CLERK_DOCKET_MODEL)"
    )]
    pub docket_model: Option<String>,

    #[arg(long = "classify-model", hide = true, allow_hyphen_values = true)]
    pub rejected_classify_model: Option<String>,
    #[arg(long = "apprise-model", hide = true, allow_hyphen_values = true)]
    pub rejected_apprise_model: Option<String>,
    #[arg(long = "audit-model", hide = true, allow_hyphen_values = true)]
    pub rejected_audit_model: Option<String>,
}

impl VetNodeModelArgs {
    /// Validates closure scoping and returns the map of explicit node model overrides.
    pub fn resolve_node_models(&self) -> Result<BTreeMap<HeuristicNode, String>, CliError> {
        for (flag, val) in [
            ("--classify-model", &self.rejected_classify_model),
            ("--apprise-model", &self.rejected_apprise_model),
            ("--audit-model", &self.rejected_audit_model),
        ] {
            reject_out_of_closure_model_flag(
                flag,
                val,
                "vet",
                "`--vet-model <PROVIDER:MODEL>`, `--admit-model <PROVIDER:MODEL>`, or `--docket-model <PROVIDER:MODEL>`",
            )?;
        }
        let mut map = BTreeMap::new();
        insert_opt(&mut map, HeuristicNode::Docket, &self.docket_model);
        insert_opt(&mut map, HeuristicNode::Admit, &self.admit_model);
        insert_opt(&mut map, HeuristicNode::Vet, &self.vet_model);
        Ok(map)
    }

    /// Returns `true` when any closure `--<node>-model` flag was explicitly supplied.
    pub fn has_overrides(&self) -> bool {
        self.docket_model.is_some() || self.admit_model.is_some() || self.vet_model.is_some()
    }
}

/// Closure-scoped `[docket, admit, vet, audit]` model argument group for `canon-clerk audit`.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct AuditNodeModelArgs {
    /// Canonical `<provider>:<model>` override for `audit` (env: `CANON_CLERK_AUDIT_MODEL`).
    #[arg(
        long = "audit-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for audit (fallback env: CANON_CLERK_AUDIT_MODEL)"
    )]
    pub audit_model: Option<String>,

    /// Canonical `<provider>:<model>` override for upstream `vet` (env: `CANON_CLERK_VET_MODEL`).
    #[arg(
        long = "vet-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for upstream vet (fallback env: CANON_CLERK_VET_MODEL)"
    )]
    pub vet_model: Option<String>,

    /// Canonical `<provider>:<model>` override for upstream `admit` (env: `CANON_CLERK_ADMIT_MODEL`).
    #[arg(
        long = "admit-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for upstream admit (fallback env: CANON_CLERK_ADMIT_MODEL)"
    )]
    pub admit_model: Option<String>,

    /// Canonical `<provider>:<model>` override for upstream `docket` (env: `CANON_CLERK_DOCKET_MODEL`).
    #[arg(
        long = "docket-model",
        value_name = "PROVIDER:MODEL",
        help_heading = "Model & Reasoning Options",
        help = "Canonical <provider>:<model> override for upstream docket (fallback env: CANON_CLERK_DOCKET_MODEL)"
    )]
    pub docket_model: Option<String>,

    #[arg(long = "classify-model", hide = true, allow_hyphen_values = true)]
    pub rejected_classify_model: Option<String>,
    #[arg(long = "apprise-model", hide = true, allow_hyphen_values = true)]
    pub rejected_apprise_model: Option<String>,
}

impl AuditNodeModelArgs {
    /// Validates closure scoping and returns the map of explicit node model overrides.
    pub fn resolve_node_models(&self) -> Result<BTreeMap<HeuristicNode, String>, CliError> {
        for (flag, val) in [
            ("--classify-model", &self.rejected_classify_model),
            ("--apprise-model", &self.rejected_apprise_model),
        ] {
            reject_out_of_closure_model_flag(
                flag,
                val,
                "audit",
                "`--audit-model`, `--vet-model`, `--admit-model`, or `--docket-model`",
            )?;
        }
        let mut map = BTreeMap::new();
        insert_opt(&mut map, HeuristicNode::Docket, &self.docket_model);
        insert_opt(&mut map, HeuristicNode::Admit, &self.admit_model);
        insert_opt(&mut map, HeuristicNode::Vet, &self.vet_model);
        insert_opt(&mut map, HeuristicNode::Audit, &self.audit_model);
        Ok(map)
    }

    /// Returns `true` when any closure `--<node>-model` flag was explicitly supplied.
    pub fn has_overrides(&self) -> bool {
        self.docket_model.is_some()
            || self.admit_model.is_some()
            || self.vet_model.is_some()
            || self.audit_model.is_some()
    }
}

pub use crate::cli::tuning_args::RejectedUnqualifiedTuningArgs;
pub(crate) use crate::cli::tuning_args::check_retired_tuning_env_vars;

fn insert_opt(
    map: &mut BTreeMap<HeuristicNode, String>,
    node: HeuristicNode,
    val: &Option<String>,
) {
    if let Some(raw) = val {
        map.insert(node, raw.clone());
    }
}

fn reject_out_of_closure_model_flag(
    flag: &str,
    val: &Option<String>,
    subcommand: &str,
    valid_flags_hint: &str,
) -> Result<(), CliError> {
    if val.is_some() {
        return Err(CliError::usage(format!(
            "Out-of-closure flag `{flag}` is not valid for `canon-clerk {subcommand}`.\n  \
             Hint: Pass {valid_flags_hint} on `canon-clerk {subcommand}`."
        )));
    }
    Ok(())
}
