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

//! Short-circuit checks and projected-canon reference hydration for `canon-clerk advise`.

use super::AdviseArgs;
use super::github_comment::publish_github_issue_comment_if_enabled;
use super::render::{AdviseWatermarks, render_advise_output};
use super::stages::AdviseJitOutcome;
use crate::audit::resolve_canon_reference_paths;
use crate::caseload::{
    ApprisalStatus, Caseload, CaseloadAdvisory, SalienceStatus, ScreeningOutcome,
};
use crate::cli::CliError;
use crate::cli::apprise::render::AppriseThresholds;
use crate::cli::provenance::StageDisposition;
use crate::cli::scheduler::ClosureBackend;
use crate::discover::WorkspaceSnapshot;
use crate::github::GithubIssueCommentTarget;
use std::collections::BTreeSet;
use std::io::Write;

pub(super) fn check_post_apprise_short_circuit(
    caseload: &Caseload,
    survey_disp: StageDisposition,
    configure_disp: StageDisposition,
    screen_disp: StageDisposition,
    apprise_disp: StageDisposition,
) -> Option<AdviseJitOutcome> {
    let apprisal = caseload.apprisal.as_ref()?;
    if apprisal.applicable_count() == 0 {
        return Some(build_empty_applicable_outcome(
            caseload.clone(),
            survey_disp,
            configure_disp,
            screen_disp,
            apprise_disp,
        ));
    }
    if apprisal.has_salience_triage() && apprisal.salient_count() == 0 {
        return Some(build_all_baseline_outcome(
            caseload.clone(),
            survey_disp,
            configure_disp,
            screen_disp,
            apprise_disp,
        ));
    }
    None
}

pub(super) fn check_pre_populated_short_circuits(
    caseload: &Caseload,
    survey_disp: StageDisposition,
) -> Option<AdviseJitOutcome> {
    if let Some(gated) = check_screen_gate(
        caseload,
        survey_disp,
        StageDisposition::PrePopulated,
        StageDisposition::PrePopulated,
    ) {
        return Some(gated);
    }
    if caseload
        .apprisal
        .as_ref()
        .is_some_and(|a| a.applicable_count() == 0)
    {
        return Some(build_empty_applicable_outcome(
            caseload.clone(),
            survey_disp,
            StageDisposition::PrePopulated,
            StageDisposition::PrePopulated,
            StageDisposition::PrePopulated,
        ));
    }
    if caseload
        .apprisal
        .as_ref()
        .is_some_and(|a| a.has_salience_triage() && a.salient_count() == 0)
    {
        return Some(build_all_baseline_outcome(
            caseload.clone(),
            survey_disp,
            StageDisposition::PrePopulated,
            StageDisposition::PrePopulated,
            StageDisposition::PrePopulated,
        ));
    }
    None
}

pub(super) fn check_screen_gate(
    caseload: &Caseload,
    survey_disp: StageDisposition,
    configure_disp: StageDisposition,
    screen_disp: StageDisposition,
) -> Option<AdviseJitOutcome> {
    let scr = caseload.screening.as_ref()?;
    match scr.outcome {
        ScreeningOutcome::Adversarial => Some(AdviseJitOutcome::HaltedAdversarial {
            caseload: caseload.clone(),
            survey_disp,
            configure_disp,
            screen_disp,
        }),
        ScreeningOutcome::OutOfScope | ScreeningOutcome::NonActionable => {
            Some(AdviseJitOutcome::ShortCircuitedNonEligible {
                caseload: caseload.clone(),
                survey_disp,
                configure_disp,
                screen_disp,
            })
        }
        ScreeningOutcome::Eligible => None,
    }
}

pub(super) fn build_empty_applicable_outcome(
    caseload: Caseload,
    survey_disp: StageDisposition,
    configure_disp: StageDisposition,
    screen_disp: StageDisposition,
    apprise_disp: StageDisposition,
) -> AdviseJitOutcome {
    let inquiry_kind = caseload.screening.as_ref().map(|s| s.kind);
    let survey_files = caseload
        .survey
        .as_ref()
        .map(|s| s.files.keys().cloned().collect())
        .unwrap_or_default();
    let enriched = caseload.with_advisory(CaseloadAdvisory::empty(inquiry_kind, survey_files));
    AdviseJitOutcome::Completed {
        caseload: enriched,
        survey_disp,
        configure_disp,
        screen_disp,
        apprise_disp,
        advise_disp: StageDisposition::SkippedEmptyApplicable,
    }
}

pub(super) fn build_all_baseline_outcome(
    caseload: Caseload,
    survey_disp: StageDisposition,
    configure_disp: StageDisposition,
    screen_disp: StageDisposition,
    apprise_disp: StageDisposition,
) -> AdviseJitOutcome {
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
    AdviseJitOutcome::Completed {
        caseload: enriched,
        survey_disp,
        configure_disp,
        screen_disp,
        apprise_disp,
        advise_disp: StageDisposition::SkippedAllBaseline,
    }
}

pub(super) fn hydrate_applicable_references(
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

#[allow(
    clippy::too_many_arguments,
    reason = "Internal finalizer threading CLI args, JIT outcome, watermarks, thresholds, comment target, and stdout"
)]
pub(super) fn finalize_advise_jit_outcome(
    args: &AdviseArgs,
    jit: AdviseJitOutcome,
    intake_disp: StageDisposition,
    discover_disp: StageDisposition,
    validate_disp: StageDisposition,
    total_workspace_canons: Option<usize>,
    thresholds: AppriseThresholds,
    comment_target: Option<&GithubIssueCommentTarget>,
    stdout: &mut dyn Write,
) -> Result<Caseload, CliError> {
    match jit {
        AdviseJitOutcome::Completed {
            caseload,
            survey_disp,
            configure_disp,
            screen_disp,
            apprise_disp,
            advise_disp,
        } => {
            args.io.write_output_caseload(&caseload)?;
            let wm = AdviseWatermarks {
                intake: intake_disp,
                discover: discover_disp,
                validate: validate_disp,
                survey: survey_disp,
                configure: configure_disp,
                screen: screen_disp,
                apprise: apprise_disp,
                advise: advise_disp,
                total_workspace_canons,
                thresholds,
            };
            render_advise_output(args, &caseload, &wm, stdout)?;
            publish_github_issue_comment_if_enabled(
                args.io.output_caseload.as_deref(),
                &caseload,
                comment_target,
            )?;
            Ok(caseload)
        }
        AdviseJitOutcome::ShortCircuitedNonEligible {
            caseload,
            survey_disp,
            configure_disp,
            screen_disp,
        } => {
            args.io.write_output_caseload(&caseload)?;
            let wm = AdviseWatermarks {
                intake: intake_disp,
                discover: discover_disp,
                validate: validate_disp,
                survey: survey_disp,
                configure: configure_disp,
                screen: screen_disp,
                apprise: StageDisposition::SkippedScreenNonEligible,
                advise: StageDisposition::SkippedScreenNonEligible,
                total_workspace_canons,
                thresholds,
            };
            render_advise_output(args, &caseload, &wm, stdout)?;
            publish_github_issue_comment_if_enabled(
                args.io.output_caseload.as_deref(),
                &caseload,
                comment_target,
            )?;
            Ok(caseload)
        }
        AdviseJitOutcome::HaltedAdversarial {
            caseload,
            survey_disp,
            configure_disp,
            screen_disp,
        } => {
            args.io.write_output_caseload(&caseload)?;
            let wm = AdviseWatermarks {
                intake: intake_disp,
                discover: discover_disp,
                validate: validate_disp,
                survey: survey_disp,
                configure: configure_disp,
                screen: screen_disp,
                apprise: StageDisposition::HaltedScreenAdversarial,
                advise: StageDisposition::HaltedScreenAdversarial,
                total_workspace_canons,
                thresholds,
            };
            render_advise_output(args, &caseload, &wm, stdout)?;
            let good_faith = caseload
                .screening
                .as_ref()
                .map_or(0.0, |s| s.scores.good_faith);
            let outcome_str = caseload
                .screening
                .as_ref()
                .map_or(ScreeningOutcome::Adversarial.as_str(), |s| {
                    s.outcome.as_str()
                });
            Err(CliError::runtime(format!(
                "Prospective inquiry screened as `{outcome_str}` (good_faith {good_faith:.2} < {:.2}); halting `advise` before downstream evaluation.\n  \
                 Hint: Run `canon-clerk screen --json` to inspect `.screening` scores, revise the inquiry if it was flagged in error, or adjust `--screen-threshold <FLOAT>` (`CANON_CLERK_SCREEN_THRESHOLD`).",
                thresholds.screen
            )))
        }
    }
}
