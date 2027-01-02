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

//! Pre-populated short-circuit checks and target section clearing for the Adjudication Track scheduler.

use super::fold::{fold_vetted_and_cleared_to_verdict, fold_vetted_to_verdict};
use super::{
    AdjudicationDispositions, AdjudicationOutcome, AdjudicationPlan, AdjudicationTarget,
    PrePopulatedStages, has_escalated_cases,
};
use crate::caseload::{
    Caseload, CaseloadDismissal, CaseloadEvidence, CaseloadTrial, CaseloadVerdict, CaseloadVetting,
};
use crate::cli::provenance::StageDisposition;

pub(super) fn clear_target_sections(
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
            caseload.trial = None;
            caseload.verdict = None;
        }
        AdjudicationTarget::Vet => {
            if !pre.dismissal {
                caseload.dismissal = None;
            }
            caseload.vetting = None;
            caseload.trial = None;
            caseload.verdict = None;
        }
        AdjudicationTarget::Trial => {
            if !pre.dismissal {
                caseload.dismissal = None;
            }
            if !pre.vetting {
                caseload.vetting = None;
            }
            caseload.trial = None;
            caseload.verdict = None;
        }
        AdjudicationTarget::Audit => {
            caseload.verdict = None;
        }
    }
}

pub(super) fn try_pre_populated_short_circuit(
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
        let audit_threshold = plan
            .audit
            .map_or(crate::audit::DEFAULT_AUDIT_THRESHOLD, |a| a.threshold);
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
                trial: disp,
                audit: disp,
            },
        });
    }

    if plan.target == AdjudicationTarget::Audit
        && pre.trial
        && let Some(trial) = caseload.trial.as_ref()
        && trial.failed_cases.is_empty()
        && trial.escalated_cases.is_empty()
    {
        let audit_threshold = plan
            .audit
            .map_or(crate::audit::DEFAULT_AUDIT_THRESHOLD, |a| a.threshold);
        let disp = StageDisposition::SkippedAllCleared;
        let verdict =
            fold_vetted_and_cleared_to_verdict(caseload.vetting.as_ref(), trial, audit_threshold);
        return Some(AdjudicationOutcome::Completed {
            caseload: caseload.clone().with_verdict(verdict),
            dispositions: AdjudicationDispositions {
                configure: presence_disp(caseload.config.is_some(), disp),
                docket: presence_disp(caseload.docket.is_some(), disp),
                admit: presence_disp(caseload.evidence.is_some(), disp),
                dismiss: presence_disp(caseload.dismissal.is_some(), disp),
                vet: presence_disp(caseload.vetting.is_some(), disp),
                trial: StageDisposition::PrePopulated,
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
        return Some(AdjudicationOutcome::Completed {
            caseload: populate_empty_tail(caseload.clone(), plan.target),
            dispositions: AdjudicationDispositions {
                configure: presence_disp(caseload.config.is_some(), disp),
                docket: presence_disp(caseload.docket.is_some(), disp),
                admit: StageDisposition::PrePopulated,
                dismiss: disp,
                vet: disp,
                trial: disp,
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
        let out = populate_empty_tail(
            caseload.clone().with_evidence(CaseloadEvidence::default()),
            plan.target,
        );
        return Some(AdjudicationOutcome::Completed {
            caseload: out,
            dispositions: AdjudicationDispositions {
                configure: presence_disp(caseload.config.is_some(), disp),
                docket: StageDisposition::PrePopulated,
                admit: disp,
                dismiss: disp,
                vet: disp,
                trial: disp,
                audit: disp,
            },
        });
    }

    None
}

fn populate_empty_tail(out: Caseload, target: AdjudicationTarget) -> Caseload {
    match target {
        AdjudicationTarget::Docket | AdjudicationTarget::Admit => out,
        AdjudicationTarget::Dismiss => out.with_dismissal(CaseloadDismissal::default()),
        AdjudicationTarget::Vet => out
            .with_dismissal(CaseloadDismissal::default())
            .with_vetting(CaseloadVetting::default()),
        AdjudicationTarget::Trial => out
            .with_dismissal(CaseloadDismissal::default())
            .with_vetting(CaseloadVetting::default())
            .with_trial(CaseloadTrial::default()),
        AdjudicationTarget::Audit => out.with_verdict(CaseloadVerdict::default()),
    }
}

const fn presence_disp(present: bool, fallback: StageDisposition) -> StageDisposition {
    if present {
        StageDisposition::PrePopulated
    } else {
        fallback
    }
}
