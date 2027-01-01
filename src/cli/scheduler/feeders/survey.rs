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

//! Survey Feeder runner (`survey`: bounded repository-identity context collection).

use crate::caseload::{Caseload, CaseloadSurvey};
use crate::cli::CliError;
use crate::cli::provenance::StageDisposition;
use crate::cli::scheduler::ClosureBackend;
use crate::cli::survey::{SurveyPolicyArgs, map_survey_error};
use crate::survey::execute_survey_on_disk;
use crate::telemetry::{PipelineStage, TelemetrySession};
use std::collections::BTreeMap;
use std::path::Path;

/// Source backing Survey Feeder execution (`Disk` or hermetic empty survey).
#[derive(Debug, Clone, Copy)]
pub(crate) enum SurveySource<'a> {
    /// Read repository-identity files from `workspace_root` on disk.
    Disk(&'a Path),
    /// Emit an empty [`CaseloadSurvey`] without touching disk (hermetic in-memory tests).
    EmptyHermetic,
}

impl<'a> SurveySource<'a> {
    /// Derives a [`SurveySource`] from a [`ClosureBackend`] (`LiveDisk` reads disk; `Hermetic` emits empty survey).
    pub(crate) const fn from_backend(backend: &'a ClosureBackend<'a>) -> Self {
        match backend {
            ClosureBackend::LiveDisk { workspace_root } => Self::Disk(workspace_root),
            ClosureBackend::Hermetic { .. } => Self::EmptyHermetic,
        }
    }

    /// Derives a [`SurveySource`] from an optional workspace root path.
    pub(crate) const fn from_optional_disk(workspace_root: Option<&'a Path>) -> Self {
        match workspace_root {
            Some(root) => Self::Disk(root),
            None => Self::EmptyHermetic,
        }
    }
}

/// Bundled parameters for [`resolve_cascade_survey`].
pub(crate) struct CascadeSurveyRequest<'a> {
    /// Transitive `--survey-*` and `--no-survey-context` CLI options.
    pub(crate) policy: &'a SurveyPolicyArgs,
    /// Explicit environment variable map (injected for hermetic testing).
    pub(crate) env: &'a BTreeMap<String, String>,
    /// Disk or hermetic empty survey source.
    pub(crate) source: SurveySource<'a>,
}

/// Executes Survey Feeder `survey` within an Advisory cascade, fast-forwarding if `.survey` is
/// pre-populated and no explicit `--survey-*` / `--no-survey-context` override flags were passed.
///
/// # Errors
/// Returns [`CliError`] with usage exit code `2` on invalid survey ceilings, globs, or policy
/// files, and runtime exit code `1` on workspace I/O errors.
pub(crate) fn resolve_cascade_survey(
    request: &CascadeSurveyRequest<'_>,
    mut caseload: Caseload,
    telemetry: &TelemetrySession<'_>,
) -> Result<(Caseload, StageDisposition), CliError> {
    let survey_opts = request.policy.resolve_options(request.env)?;
    if caseload.survey.is_some() && !request.policy.has_explicit_overrides() {
        return Ok((caseload, StageDisposition::PrePopulated));
    }
    caseload.screening = None;
    caseload.advisory = None;
    let surveyed = telemetry.run_stage(PipelineStage::Survey, |_scope| match request.source {
        SurveySource::Disk(workspace_root) => {
            execute_survey_on_disk(&survey_opts, Some(caseload), workspace_root)
                .map_err(map_survey_error)
        }
        SurveySource::EmptyHermetic => Ok(caseload.with_survey(CaseloadSurvey::default())),
    })?;
    Ok((surveyed, StageDisposition::Executed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::{RecordingTelemetrySink, SteppingTelemetryClock, TelemetryEvent};

    #[test]
    fn test_survey_feeder_fast_forward_vs_override_invalidation() {
        let sink = RecordingTelemetrySink::new();
        let clock = SteppingTelemetryClock::new(1_767_225_600_000, 5);
        let session = TelemetrySession::new(&sink, &clock);
        let env = BTreeMap::new();

        let pre = Caseload::new()
            .with_survey(CaseloadSurvey::default())
            .with_advisory(crate::caseload::CaseloadAdvisory::empty(None, vec![]));

        let default_policy = SurveyPolicyArgs::default();
        let (ff_out, ff_disp) = resolve_cascade_survey(
            &CascadeSurveyRequest {
                policy: &default_policy,
                env: &env,
                source: SurveySource::EmptyHermetic,
            },
            pre.clone(),
            &session,
        )
        .expect("fast-forward survey");
        assert_eq!(ff_disp, StageDisposition::PrePopulated);
        assert!(ff_out.advisory.is_some());
        assert!(sink.events().is_empty());

        let override_policy = SurveyPolicyArgs {
            no_survey_context: true,
            ..SurveyPolicyArgs::default()
        };
        let (exec_out, exec_disp) = resolve_cascade_survey(
            &CascadeSurveyRequest {
                policy: &override_policy,
                env: &env,
                source: SurveySource::EmptyHermetic,
            },
            pre,
            &session,
        )
        .expect("override survey");
        assert_eq!(exec_disp, StageDisposition::Executed);
        assert!(exec_out.advisory.is_none());
        assert!(exec_out.screening.is_none());
        assert_eq!(sink.events().len(), 2);
        assert!(matches!(
            sink.events()[0],
            TelemetryEvent::StageStart {
                stage: PipelineStage::Survey,
                ..
            }
        ));
    }
}
