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

//! Effective stage decision thresholds and stage execution flags projected from `Caseload`.

use crate::admit::DEFAULT_ADMIT_THRESHOLD;
use crate::audit::DEFAULT_AUDIT_THRESHOLD;
use crate::caseload::{
    Caseload, DEFAULT_CLASSIFY_THRESHOLD, DEFAULT_TRIAL_CLEAR_THRESHOLD,
    DEFAULT_TRIAL_FAIL_THRESHOLD,
};
use crate::dismiss::{
    DEFAULT_DISMISS_CONSTRUCT_PRESENT_THRESHOLD, DEFAULT_DISMISS_DIFF_TRIGGERED_THRESHOLD,
    DEFAULT_DISMISS_EXCEPTION_CLAIM_THRESHOLD, DEFAULT_DISMISS_EXCEPTION_SATISFIED_THRESHOLD,
};
use crate::docket::DEFAULT_DOCKET_THRESHOLD;
use crate::vet::{DEFAULT_VET_EVIDENCE_SUFFICIENT_THRESHOLD, DEFAULT_VET_THRESHOLD};
use serde::Serialize;

/// Effective decision thresholds applied across pipeline stages (projected from `Caseload`,
/// falling back to canonical defaults for legacy caseloads that omit threshold fields).
#[derive(Serialize, Debug, Clone, Copy, PartialEq)]
pub struct StageThresholds {
    /// Effective `classify` semantic-class matching threshold in `[0.0, 1.0]`.
    pub classify: f64,
    /// Effective `docket` colorability threshold in `[0.0, 1.0]`.
    pub docket: f64,
    /// Effective `admit` evidentiary admissibility threshold in `[0.0, 1.0]`.
    pub admit: f64,
    /// Effective `vet` prima facie direct-compliance threshold in `[0.0, 1.0]`.
    pub vet: f64,
    /// Effective `vet` exception-claim escalation threshold in `[0.0, 1.0]`.
    pub vet_exception: f64,
    /// Effective `vet` governed-construct absence clearance threshold in `[0.0, 1.0]`.
    pub vet_construct_present: f64,
    /// Effective `vet` statute-aware exception-satisfaction clearance threshold in `[0.0, 1.0]`.
    pub vet_exception_satisfied: f64,
    /// Effective `vet` diff-unaffected clearance threshold in `[0.0, 1.0]`.
    pub vet_diff_triggered: f64,
    /// Effective `vet` context-enriched re-vet promotion threshold in `[0.0, 1.0]`.
    pub vet_evidence_sufficient: f64,
    /// Effective `trial` affirmative `compliant` clearance threshold in `[0.0, 1.0]`.
    pub trial_clear: f64,
    /// Effective `trial` affirmative `violates` failure threshold in `[0.0, 1.0]`.
    pub trial_fail: f64,
    /// Effective `audit` substantive compliance threshold in `[0.0, 1.0]`.
    pub audit: f64,
}

impl StageThresholds {
    pub(super) fn from_caseload(caseload: &Caseload) -> Self {
        Self {
            classify: caseload
                .classification
                .as_ref()
                .map_or(DEFAULT_CLASSIFY_THRESHOLD, |x| x.threshold),
            docket: caseload
                .docket
                .as_ref()
                .and_then(|x| x.threshold)
                .unwrap_or(DEFAULT_DOCKET_THRESHOLD),
            admit: caseload
                .evidence
                .as_ref()
                .and_then(|x| x.threshold)
                .unwrap_or(DEFAULT_ADMIT_THRESHOLD),
            vet: caseload
                .vetting
                .as_ref()
                .and_then(|x| x.threshold)
                .unwrap_or(DEFAULT_VET_THRESHOLD),
            vet_exception: caseload
                .dismissal
                .as_ref()
                .and_then(|x| x.exception_claim_threshold)
                .unwrap_or(DEFAULT_DISMISS_EXCEPTION_CLAIM_THRESHOLD),
            vet_construct_present: caseload
                .dismissal
                .as_ref()
                .and_then(|x| x.construct_present_threshold)
                .unwrap_or(DEFAULT_DISMISS_CONSTRUCT_PRESENT_THRESHOLD),
            vet_exception_satisfied: caseload
                .dismissal
                .as_ref()
                .and_then(|x| x.exception_satisfied_threshold)
                .unwrap_or(DEFAULT_DISMISS_EXCEPTION_SATISFIED_THRESHOLD),
            vet_diff_triggered: caseload
                .dismissal
                .as_ref()
                .and_then(|x| x.diff_triggered_threshold)
                .unwrap_or(DEFAULT_DISMISS_DIFF_TRIGGERED_THRESHOLD),
            vet_evidence_sufficient: caseload
                .vetting
                .as_ref()
                .and_then(|x| x.evidence_sufficient_threshold)
                .unwrap_or(DEFAULT_VET_EVIDENCE_SUFFICIENT_THRESHOLD),
            trial_clear: caseload
                .trial
                .as_ref()
                .and_then(|x| x.clear_threshold)
                .unwrap_or(DEFAULT_TRIAL_CLEAR_THRESHOLD),
            trial_fail: caseload
                .trial
                .as_ref()
                .and_then(|x| x.fail_threshold)
                .unwrap_or(DEFAULT_TRIAL_FAIL_THRESHOLD),
            audit: caseload
                .verdict
                .as_ref()
                .and_then(|x| x.threshold)
                .unwrap_or(DEFAULT_AUDIT_THRESHOLD),
        }
    }
}

impl Default for StageThresholds {
    fn default() -> Self {
        Self::from_caseload(&Caseload::default())
    }
}

/// Pipeline stages recorded as executed in the projected `Caseload`.
#[derive(Serialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExecutedStages {
    /// Whether the `discover` stage executed.
    pub discover: bool,
    /// Whether the `classify` stage executed.
    pub classify: bool,
    /// Whether the `docket` stage executed.
    pub docket: bool,
    /// Whether the `admit` stage executed.
    pub admit: bool,
    /// Whether the `vet` stage executed.
    pub vet: bool,
    /// Whether the `trial` stage executed.
    pub trial: bool,
    /// Whether the `audit` stage executed.
    pub audit: bool,
}

impl ExecutedStages {
    pub(super) fn from_caseload(caseload: &Caseload) -> Self {
        Self {
            discover: caseload.discovery.is_some(),
            classify: caseload.classification.is_some(),
            docket: caseload.docket.is_some(),
            admit: caseload.evidence.is_some(),
            vet: caseload.vetting.is_some(),
            trial: caseload.trial.is_some(),
            audit: caseload.verdict.is_some(),
        }
    }
}
