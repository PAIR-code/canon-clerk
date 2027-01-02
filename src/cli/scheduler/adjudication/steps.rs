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

//! Stage option resolution and sequential execution steps for the Adjudication Track spine.

use super::fold::fold_vetted_and_cleared_to_verdict;
use super::options::ResolvedAdjudicationOptions;
use super::{
    AdjudicationDispositions, AdjudicationOutcome, AdjudicationTarget, PrePopulatedStages,
    has_escalated_cases,
};
use crate::admit::{AdmitOptions, execute_admit};
use crate::audit::execute_audit;
use crate::caseload::{
    Caseload, CaseloadDismissal, CaseloadEvidence, CaseloadTrial, CaseloadVerdict, CaseloadVetting,
};
use crate::cli::CliError;
use crate::cli::classify::{ClassifyStageArgs, run_lazy_pipeline_classify};
use crate::cli::hydration::{
    populate_live_case_and_reference_snapshots, populate_live_target_snapshots,
};
use crate::cli::provenance::StageDisposition;
use crate::cli::scheduler::ClosureBackend;
use crate::configure::StoredConfig;
use crate::discover::WorkspaceSnapshot;
use crate::dismiss::{DismissOptions, execute_dismiss};
use crate::docket::{DocketOptions, execute_docket};
use crate::provider::StructuredModelProvider;
use crate::telemetry::{PipelineStage, TelemetrySession};
use crate::trial::{TrialOptions, execute_trial};
use crate::vet::{VetOptions, execute_vet};
use std::collections::BTreeMap;
use std::time::Duration;

pub(super) struct StageExecContext<'a> {
    pub(super) snapshot: &'a mut WorkspaceSnapshot,
    pub(super) backend: &'a ClosureBackend<'a>,
    pub(super) provider: &'a dyn StructuredModelProvider,
    pub(super) telemetry: &'a TelemetrySession<'a>,
}

pub(super) fn maybe_run_lazy_classify(
    skip: bool,
    configured: Caseload,
    classify_args: &ClassifyStageArgs,
    env: &BTreeMap<String, String>,
    stored: Option<&StoredConfig>,
    timeout: Duration,
    exec: &StageExecContext<'_>,
) -> Result<Caseload, CliError> {
    if skip {
        return Ok(configured);
    }
    run_lazy_pipeline_classify(
        configured,
        classify_args,
        env,
        stored,
        timeout,
        exec.snapshot,
        exec.backend,
        exec.provider,
        exec.telemetry,
    )
}

pub(super) fn execute_configured_spine(
    target: AdjudicationTarget,
    configured: Caseload,
    configure_disp: StageDisposition,
    pre: PrePopulatedStages,
    opts: &ResolvedAdjudicationOptions,
    exec: &mut StageExecContext<'_>,
) -> Result<AdjudicationOutcome, CliError> {
    let mut disps = AdjudicationDispositions {
        configure: configure_disp,
        docket: StageDisposition::Executed,
        admit: StageDisposition::Executed,
        dismiss: StageDisposition::Executed,
        vet: StageDisposition::Executed,
        trial: StageDisposition::Executed,
        audit: StageDisposition::Executed,
    };

    let (after_docket, docket_disp) =
        run_docket_step(configured, pre.docket || pre.evidence, &opts.docket, exec)?;
    disps.docket = docket_disp;
    if target == AdjudicationTarget::Docket {
        return Ok(AdjudicationOutcome::Completed {
            caseload: after_docket,
            dispositions: disps,
        });
    }

    if !pre.evidence
        && after_docket
            .docket
            .as_ref()
            .is_some_and(|d| d.active_docket.is_empty())
    {
        return Ok(short_circuit_empty_docket(target, after_docket, disps));
    }

    let admit_opts = opts
        .admit
        .as_ref()
        .ok_or_else(|| CliError::runtime("Adjudication scheduler missing `admit` options."))?;
    let (after_admit, admit_disp) = run_admit_step(after_docket, pre.evidence, admit_opts, exec)?;
    disps.admit = admit_disp;
    if target == AdjudicationTarget::Admit {
        return Ok(AdjudicationOutcome::Completed {
            caseload: after_admit,
            dispositions: disps,
        });
    }

    if after_admit
        .evidence
        .as_ref()
        .is_some_and(|ev| ev.active_cases.is_empty())
    {
        return Ok(short_circuit_zero_evidence(target, after_admit, disps));
    }

    let dismiss_opts = opts
        .dismiss
        .as_ref()
        .ok_or_else(|| CliError::runtime("Adjudication scheduler missing `dismiss` options."))?;
    populate_live_case_and_reference_snapshots(
        &after_admit,
        exec.snapshot,
        exec.backend,
        dismiss_opts.diff_head_lines,
    )?;

    let (after_dismiss, dismiss_disp) = run_dismiss_step(
        after_admit,
        pre.dismissal || pre.vetting,
        dismiss_opts,
        exec,
    )?;
    disps.dismiss = dismiss_disp;
    if target == AdjudicationTarget::Dismiss {
        return Ok(AdjudicationOutcome::Completed {
            caseload: after_dismiss,
            dispositions: disps,
        });
    }

    execute_vet_and_audit_tail(target, after_dismiss, pre, opts, disps, exec)
}

fn short_circuit_empty_docket(
    target: AdjudicationTarget,
    caseload: Caseload,
    mut disps: AdjudicationDispositions,
) -> AdjudicationOutcome {
    let mut out = caseload.with_evidence(CaseloadEvidence::default());
    if target.includes_dismiss() {
        out = out.with_dismissal(CaseloadDismissal::default());
    }
    if target == AdjudicationTarget::Vet || target == AdjudicationTarget::Trial {
        out = out.with_vetting(CaseloadVetting::default());
    }
    if target == AdjudicationTarget::Trial {
        out = out.with_trial(CaseloadTrial::default());
    }
    if target.includes_audit() {
        out = out.with_verdict(CaseloadVerdict::default());
    }
    disps.admit = StageDisposition::SkippedEmptyDocket;
    disps.dismiss = StageDisposition::SkippedEmptyDocket;
    disps.vet = StageDisposition::SkippedEmptyDocket;
    disps.trial = StageDisposition::SkippedEmptyDocket;
    disps.audit = StageDisposition::SkippedEmptyDocket;
    AdjudicationOutcome::Completed {
        caseload: out,
        dispositions: disps,
    }
}

fn short_circuit_zero_evidence(
    target: AdjudicationTarget,
    caseload: Caseload,
    mut disps: AdjudicationDispositions,
) -> AdjudicationOutcome {
    let mut out = caseload.with_dismissal(CaseloadDismissal::default());
    if target == AdjudicationTarget::Vet || target == AdjudicationTarget::Trial {
        out = out.with_vetting(CaseloadVetting::default());
    }
    if target == AdjudicationTarget::Trial {
        out = out.with_trial(CaseloadTrial::default());
    }
    if target.includes_audit() {
        out = out.with_verdict(CaseloadVerdict::default());
    }
    disps.dismiss = StageDisposition::SkippedZeroEvidence;
    disps.vet = StageDisposition::SkippedZeroEvidence;
    disps.trial = StageDisposition::SkippedZeroEvidence;
    disps.audit = StageDisposition::SkippedZeroEvidence;
    AdjudicationOutcome::Completed {
        caseload: out,
        dispositions: disps,
    }
}

fn execute_vet_and_audit_tail(
    target: AdjudicationTarget,
    after_dismiss: Caseload,
    pre: PrePopulatedStages,
    opts: &ResolvedAdjudicationOptions,
    mut disps: AdjudicationDispositions,
    exec: &mut StageExecContext<'_>,
) -> Result<AdjudicationOutcome, CliError> {
    if after_dismiss
        .dismissal
        .as_ref()
        .is_some_and(CaseloadDismissal::is_all_dismissed)
    {
        let mut out = after_dismiss
            .with_vetting(CaseloadVetting::default())
            .with_trial(CaseloadTrial::default());
        if let Some(audit_opts) = opts.audit.as_ref() {
            out = out.with_verdict(CaseloadVerdict::default().with_threshold(audit_opts.threshold));
        }
        disps.vet = StageDisposition::SkippedAllDismissed;
        disps.trial = StageDisposition::SkippedAllDismissed;
        disps.audit = StageDisposition::SkippedAllDismissed;
        return Ok(AdjudicationOutcome::Completed {
            caseload: out,
            dispositions: disps,
        });
    }

    let vet_opts = opts
        .vet
        .as_ref()
        .ok_or_else(|| CliError::runtime("Adjudication scheduler missing `vet` options."))?;
    let (after_vet, vet_disp) = if !pre.vetting
        && after_dismiss
            .dismissal
            .as_ref()
            .is_some_and(|dm| dm.retained_cases.is_empty())
    {
        (
            after_dismiss.with_vetting(CaseloadVetting::default()),
            StageDisposition::SkippedNoRetainedCases,
        )
    } else {
        run_vet_step(after_dismiss, pre.vetting, vet_opts, exec)?
    };
    disps.vet = vet_disp;

    if target == AdjudicationTarget::Vet {
        return Ok(AdjudicationOutcome::Completed {
            caseload: after_vet,
            dispositions: disps,
        });
    }

    execute_trial_and_audit_tail(target, after_vet, pre, opts, disps, exec)
}

fn execute_trial_and_audit_tail(
    target: AdjudicationTarget,
    after_vet: Caseload,
    pre: PrePopulatedStages,
    opts: &ResolvedAdjudicationOptions,
    mut disps: AdjudicationDispositions,
    exec: &mut StageExecContext<'_>,
) -> Result<AdjudicationOutcome, CliError> {
    let trial_opts = opts
        .trial
        .as_ref()
        .ok_or_else(|| CliError::runtime("Adjudication scheduler missing `trial` options."))?;
    let (after_trial, trial_disp) = if !pre.trial
        && !has_escalated_cases(&after_vet)
        && after_vet
            .vetting
            .as_ref()
            .is_some_and(CaseloadVetting::is_all_vetted)
    {
        (
            after_vet.with_trial(CaseloadTrial::default().with_thresholds(trial_opts.thresholds)),
            StageDisposition::SkippedAllVetted,
        )
    } else {
        run_trial_step(after_vet, pre.trial, trial_opts, exec)?
    };
    disps.trial = trial_disp;

    if target == AdjudicationTarget::Trial {
        return Ok(AdjudicationOutcome::Completed {
            caseload: after_trial,
            dispositions: disps,
        });
    }

    let audit_opts = opts
        .audit
        .as_ref()
        .ok_or_else(|| CliError::runtime("Adjudication scheduler missing `audit` options."))?;
    if let Some(trial) = after_trial.trial.as_ref()
        && trial.failed_cases.is_empty()
        && trial.escalated_cases.is_empty()
    {
        let verdict = fold_vetted_and_cleared_to_verdict(
            after_trial.vetting.as_ref(),
            trial,
            audit_opts.threshold,
        );
        disps.audit = if trial.cleared_cases.is_empty() {
            StageDisposition::SkippedAllVetted
        } else {
            StageDisposition::SkippedAllCleared
        };
        return Ok(AdjudicationOutcome::Completed {
            caseload: after_trial.with_verdict(verdict),
            dispositions: disps,
        });
    }

    let after_audit = exec
        .telemetry
        .run_stage(PipelineStage::Audit, |scope| {
            let instrumented = scope.instrument_provider(exec.provider);
            execute_audit(audit_opts, after_trial, exec.snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))?;

    disps.audit = StageDisposition::Executed;
    Ok(AdjudicationOutcome::Completed {
        caseload: after_audit,
        dispositions: disps,
    })
}

fn run_docket_step(
    configured: Caseload,
    skip_docket: bool,
    docket_opts: &DocketOptions,
    exec: &StageExecContext<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if skip_docket {
        let disp = if configured.docket.is_some() {
            StageDisposition::PrePopulated
        } else {
            StageDisposition::SkippedZeroEvidence
        };
        return Ok((configured, disp));
    }
    let mut cleared = configured;
    cleared.docket = None;
    cleared.evidence = None;
    cleared.dismissal = None;
    cleared.vetting = None;
    let docketed = exec
        .telemetry
        .run_stage(PipelineStage::Docket, |scope| {
            let instrumented = scope.instrument_provider(exec.provider);
            execute_docket(docket_opts, cleared, exec.snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))?;
    Ok((docketed, StageDisposition::Executed))
}

fn run_admit_step(
    after_docket: Caseload,
    evidence_pre: bool,
    admit_opts: &AdmitOptions,
    exec: &mut StageExecContext<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if evidence_pre {
        return Ok((after_docket, StageDisposition::PrePopulated));
    }
    let mut cleared = after_docket;
    cleared.evidence = None;
    cleared.dismissal = None;
    cleared.vetting = None;
    populate_live_target_snapshots(
        &cleared,
        exec.snapshot,
        exec.backend,
        admit_opts.diff_head_lines,
    );
    let admitted = exec
        .telemetry
        .run_stage(PipelineStage::Admit, |scope| {
            let instrumented = scope.instrument_provider(exec.provider);
            execute_admit(admit_opts, cleared, exec.snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))?;
    Ok((admitted, StageDisposition::Executed))
}

fn run_dismiss_step(
    after_admit: Caseload,
    skip_dismiss: bool,
    dismiss_opts: &DismissOptions,
    exec: &StageExecContext<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if skip_dismiss {
        let disp = if after_admit.dismissal.is_some() {
            StageDisposition::PrePopulated
        } else {
            StageDisposition::SkippedAbsentVetting
        };
        return Ok((after_admit, disp));
    }
    let mut cleared = after_admit;
    cleared.dismissal = None;
    cleared.vetting = None;
    let dismissed = exec
        .telemetry
        .run_stage(PipelineStage::Dismiss, |scope| {
            let instrumented = scope.instrument_provider(exec.provider);
            execute_dismiss(dismiss_opts, cleared, exec.snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))?;
    Ok((dismissed, StageDisposition::Executed))
}

fn run_vet_step(
    after_dismiss: Caseload,
    vetting_pre: bool,
    vet_opts: &VetOptions,
    exec: &StageExecContext<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if vetting_pre {
        return Ok((after_dismiss, StageDisposition::PrePopulated));
    }
    let mut cleared = after_dismiss;
    cleared.vetting = None;
    cleared.trial = None;
    let vetted = exec
        .telemetry
        .run_stage(PipelineStage::Vet, |scope| {
            let instrumented = scope.instrument_provider(exec.provider);
            execute_vet(vet_opts, cleared, exec.snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))?;
    Ok((vetted, StageDisposition::Executed))
}

fn run_trial_step(
    after_vet: Caseload,
    trial_pre: bool,
    trial_opts: &TrialOptions,
    exec: &StageExecContext<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if trial_pre {
        return Ok((after_vet, StageDisposition::PrePopulated));
    }
    let mut cleared = after_vet;
    cleared.trial = None;
    let trialed = exec
        .telemetry
        .run_stage(PipelineStage::Trial, |scope| {
            let instrumented = scope.instrument_provider(exec.provider);
            execute_trial(trial_opts, cleared, exec.snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))?;
    Ok((trialed, StageDisposition::Executed))
}
