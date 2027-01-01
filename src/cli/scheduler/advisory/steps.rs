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

//! Sequential stage execution steps, short-circuit builders, and reference hydration for the Advisory Track spine.

use super::options::ResolvedAdvisoryOptions;
use super::{AdvisoryDispositions, AdvisoryOutcome, AdvisoryTarget};
use crate::advise::{AdviseOptions, execute_advise};
use crate::apprise::{AppriseOptions, execute_apprise};
use crate::audit::resolve_canon_reference_paths;
use crate::caseload::{
    ApprisalStatus, Caseload, CaseloadAdvisory, SalienceStatus, ScreeningOutcome,
};
use crate::cli::CliError;
use crate::cli::provenance::StageDisposition;
use crate::cli::scheduler::ClosureBackend;
use crate::cli::screen::{map_screen_error, screen_disposition_for_outcome};
use crate::discover::WorkspaceSnapshot;
use crate::provider::StructuredModelProvider;
use crate::screen::{ScreenOptions, execute_screen};
use crate::telemetry::{PipelineStage, TelemetrySession};
use std::collections::BTreeSet;

pub(super) struct AdvisoryExecContext<'a> {
    pub(super) snapshot: Option<&'a mut WorkspaceSnapshot>,
    pub(super) backend: &'a ClosureBackend<'a>,
    pub(super) provider: &'a dyn StructuredModelProvider,
    pub(super) telemetry: &'a TelemetrySession<'a>,
}

pub(super) fn check_screen_gate(
    target: AdvisoryTarget,
    caseload: &Caseload,
    mut dispositions: AdvisoryDispositions,
) -> Option<AdvisoryOutcome> {
    if !target.includes_apprise() {
        return None;
    }
    let scr = caseload.screening.as_ref()?;
    match scr.outcome {
        ScreeningOutcome::Adversarial => {
            dispositions.apprise = StageDisposition::HaltedScreenAdversarial;
            dispositions.advise = StageDisposition::HaltedScreenAdversarial;
            Some(AdvisoryOutcome::HaltedAdversarial {
                caseload: caseload.clone(),
                dispositions,
            })
        }
        ScreeningOutcome::OutOfScope | ScreeningOutcome::NonActionable => {
            dispositions.apprise = StageDisposition::SkippedScreenNonEligible;
            dispositions.advise = StageDisposition::SkippedScreenNonEligible;
            Some(AdvisoryOutcome::ShortCircuitedNonEligible {
                caseload: caseload.clone(),
                dispositions,
            })
        }
        ScreeningOutcome::Eligible => None,
    }
}

pub(super) fn check_post_apprise_short_circuit(
    caseload: &Caseload,
    dispositions: AdvisoryDispositions,
) -> Option<AdvisoryOutcome> {
    let apprisal = caseload.apprisal.as_ref()?;
    if apprisal.applicable_count() == 0 {
        return Some(build_empty_applicable_outcome(
            caseload.clone(),
            dispositions,
        ));
    }
    if apprisal.has_salience_triage() && apprisal.salient_count() == 0 {
        return Some(build_all_baseline_outcome(caseload.clone(), dispositions));
    }
    None
}

pub(super) fn build_empty_applicable_outcome(
    caseload: Caseload,
    mut dispositions: AdvisoryDispositions,
) -> AdvisoryOutcome {
    let inquiry_kind = caseload.screening.as_ref().map(|s| s.kind);
    let survey_files = caseload
        .survey
        .as_ref()
        .map(|s| s.files.keys().cloned().collect())
        .unwrap_or_default();
    let enriched = caseload.with_advisory(CaseloadAdvisory::empty(inquiry_kind, survey_files));
    dispositions.advise = StageDisposition::SkippedEmptyApplicable;
    AdvisoryOutcome::Completed {
        caseload: enriched,
        dispositions,
    }
}

pub(super) fn build_all_baseline_outcome(
    caseload: Caseload,
    mut dispositions: AdvisoryDispositions,
) -> AdvisoryOutcome {
    let inquiry_kind = caseload.screening.as_ref().map(|s| s.kind);
    let survey_files = caseload
        .survey
        .as_ref()
        .map(|s| s.files.keys().cloned().collect())
        .unwrap_or_default();
    let baseline_canons: Vec<String> = caseload
        .apprisal
        .as_ref()
        .map(|a| {
            a.assessments
                .iter()
                .filter(|(_, item)| item.apprisal_status == ApprisalStatus::Applicable)
                .map(|(k, _)| k.clone())
                .collect()
        })
        .unwrap_or_default();
    let enriched = caseload.with_advisory(CaseloadAdvisory::all_baseline(
        inquiry_kind,
        survey_files,
        baseline_canons,
    ));
    dispositions.advise = StageDisposition::SkippedAllBaseline;
    AdvisoryOutcome::Completed {
        caseload: enriched,
        dispositions,
    }
}

pub(super) fn execute_configured_spine(
    target: AdvisoryTarget,
    configured: Caseload,
    mut disps: AdvisoryDispositions,
    opts: &ResolvedAdvisoryOptions,
    exec: &mut AdvisoryExecContext<'_>,
) -> Result<AdvisoryOutcome, CliError> {
    let (screened, screen_disp) = run_screen_step(configured, &opts.screen, exec)?;
    disps.screen = screen_disp;
    if target == AdvisoryTarget::Screen {
        return Ok(AdvisoryOutcome::Completed {
            caseload: screened,
            dispositions: disps,
        });
    }

    if let Some(gated) = check_screen_gate(target, &screened, disps) {
        return Ok(gated);
    }

    let apprise_opts = opts
        .apprise
        .as_ref()
        .ok_or_else(|| CliError::runtime("Advisory scheduler missing `apprise` options."))?;
    let (apprised, apprise_disp) = run_apprise_step(screened, apprise_opts, exec)?;
    disps.apprise = apprise_disp;
    if target == AdvisoryTarget::Apprise {
        return Ok(AdvisoryOutcome::Completed {
            caseload: apprised,
            dispositions: disps,
        });
    }

    if let Some(early) = check_post_apprise_short_circuit(&apprised, disps) {
        return Ok(early);
    }

    let advise_opts = opts
        .advise
        .as_ref()
        .ok_or_else(|| CliError::runtime("Advisory scheduler missing `advise` options."))?;
    let advised = run_advise_step(apprised, advise_opts, exec)?;
    disps.advise = StageDisposition::Executed;
    Ok(AdvisoryOutcome::Completed {
        caseload: advised,
        dispositions: disps,
    })
}

fn run_screen_step(
    configured: Caseload,
    screen_opts: &ScreenOptions,
    exec: &AdvisoryExecContext<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if configured.screening.is_some() {
        return Ok((configured, StageDisposition::PrePopulated));
    }
    let out = exec
        .telemetry
        .run_stage(PipelineStage::Screen, |scope| {
            let instrumented = scope.instrument_provider(exec.provider);
            execute_screen(screen_opts, configured, &instrumented)
        })
        .map_err(map_screen_error)?;
    let disp = out
        .screening
        .as_ref()
        .map_or(StageDisposition::Executed, |s| {
            screen_disposition_for_outcome(s.outcome)
        });
    Ok((out, disp))
}

fn run_apprise_step(
    screened: Caseload,
    apprise_opts: &AppriseOptions,
    exec: &AdvisoryExecContext<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    if screened.apprisal.is_some() {
        return Ok((screened, StageDisposition::PrePopulated));
    }
    let snapshot = exec.snapshot.as_deref().ok_or_else(|| {
        CliError::runtime(
            "Advisory scheduler missing materialized workspace snapshot for `apprise`.",
        )
    })?;
    let out = exec
        .telemetry
        .run_stage(PipelineStage::Apprise, |scope| {
            let instrumented = scope.instrument_provider(exec.provider);
            execute_apprise(apprise_opts, screened, snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))?;
    Ok((out, StageDisposition::Executed))
}

fn run_advise_step(
    apprised: Caseload,
    advise_opts: &AdviseOptions,
    exec: &mut AdvisoryExecContext<'_>,
) -> Result<Caseload, CliError> {
    let snapshot = exec.snapshot.as_deref_mut().ok_or_else(|| {
        CliError::runtime(
            "Advisory scheduler missing materialized workspace snapshot for `advise`.",
        )
    })?;
    hydrate_applicable_references(&apprised, snapshot, exec.backend);
    exec.telemetry
        .run_stage(PipelineStage::Advise, |scope| {
            let instrumented = scope.instrument_provider(exec.provider);
            execute_advise(advise_opts, apprised, snapshot, &instrumented)
        })
        .map_err(|err| CliError::usage(err.to_string()))
}

fn hydrate_applicable_references(
    caseload: &Caseload,
    snapshot: &mut WorkspaceSnapshot,
    backend: &ClosureBackend<'_>,
) {
    let ClosureBackend::LiveDisk { workspace_root } = backend else {
        return;
    };
    let Some(apprisal) = caseload.apprisal.as_ref() else {
        return;
    };
    let mut ref_paths = BTreeSet::new();
    for (canon_ref, assessment) in &apprisal.assessments {
        if assessment.apprisal_status != ApprisalStatus::Applicable
            || assessment.salience_status == Some(SalienceStatus::Baseline)
        {
            continue;
        }
        if let Some(canon) = snapshot.canons.get(canon_ref) {
            for ref_path in resolve_canon_reference_paths(canon, snapshot) {
                ref_paths.insert(ref_path);
            }
        }
    }
    if !ref_paths.is_empty() {
        let collected: Vec<String> = ref_paths.into_iter().collect();
        snapshot.populate_file_contents_from_disk(workspace_root, &collected);
    }
}
