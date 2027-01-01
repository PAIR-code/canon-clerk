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

//! Terminal output finalization for `canon-clerk apprise` after Advisory scheduler execution.

use super::render::{AppriseThresholds, AppriseWatermarks, render_apprise_output};
use super::{AppriseArgs, AppriseFormat};
use crate::caseload::{Caseload, ScreeningOutcome};
use crate::cli::CliError;
use crate::cli::provenance::StageDisposition;
use crate::cli::scheduler::advisory::AdvisoryOutcome;
use std::io::Write;

#[allow(
    clippy::too_many_arguments,
    reason = "Internal finalizer threading CLI args, scheduler outcome, watermarks, thresholds, and stdout"
)]
pub(super) fn finalize_apprise_outcome(
    args: &AppriseArgs,
    outcome: AdvisoryOutcome,
    intake_disp: StageDisposition,
    discover_disp: StageDisposition,
    validate_disp: StageDisposition,
    total_workspace_canons: Option<usize>,
    thresholds: AppriseThresholds,
    stdout: &mut dyn Write,
) -> Result<Caseload, CliError> {
    match outcome {
        AdvisoryOutcome::Completed {
            caseload,
            dispositions,
        } => {
            args.io.write_output_caseload(&caseload)?;
            let wm = AppriseWatermarks {
                intake: intake_disp,
                discover: discover_disp,
                validate: validate_disp,
                survey: dispositions.survey,
                configure: dispositions.configure,
                screen: dispositions.screen,
                apprise: dispositions.apprise,
                total_workspace_canons,
                thresholds,
            };
            render_apprise_output(args, &caseload, &wm, stdout)?;
            Ok(caseload)
        }
        AdvisoryOutcome::ShortCircuitedNonEligible {
            caseload,
            dispositions,
        } => {
            args.io.write_output_caseload(&caseload)?;
            let wm = AppriseWatermarks {
                intake: intake_disp,
                discover: discover_disp,
                validate: validate_disp,
                survey: dispositions.survey,
                configure: dispositions.configure,
                screen: dispositions.screen,
                apprise: StageDisposition::SkippedScreenNonEligible,
                total_workspace_canons,
                thresholds,
            };
            render_apprise_output(args, &caseload, &wm, stdout)?;
            Ok(caseload)
        }
        AdvisoryOutcome::HaltedAdversarial {
            caseload,
            dispositions,
        } => {
            args.io.write_output_caseload(&caseload)?;
            let wm = AppriseWatermarks {
                intake: intake_disp,
                discover: discover_disp,
                validate: validate_disp,
                survey: dispositions.survey,
                configure: dispositions.configure,
                screen: dispositions.screen,
                apprise: StageDisposition::HaltedScreenAdversarial,
                total_workspace_canons,
                thresholds,
            };
            if args.io.json || args.format != AppriseFormat::Compact {
                render_apprise_output(args, &caseload, &wm, stdout)?;
            }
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
                "Prospective inquiry screened as `{outcome_str}` (good_faith {good_faith:.2} < {:.2}); halting `apprise` before downstream evaluation.\n  \
                 Hint: Run `canon-clerk screen --json` to inspect `.screening` scores, revise the inquiry if it was flagged in error, or adjust `--screen-threshold <FLOAT>` (`CANON_CLERK_SCREEN_THRESHOLD`).",
                thresholds.screen
            )))
        }
    }
}
