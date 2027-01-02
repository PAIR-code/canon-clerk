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

//! Provenance receipt writers for adjudication stages (`dismiss`, `vet`, `trial`, and `audit`).

use crate::caseload::{
    CaseloadDismissal, CaseloadEvidence, CaseloadTrial, CaseloadVerdict, CaseloadVetting,
};
use crate::cli::provenance::{StageDisposition, fast_forward_suffix, glyph_for};
use std::io::Write;

pub(crate) fn skipped_fast_forward_reason(disp: StageDisposition) -> Option<&'static str> {
    match disp {
        StageDisposition::SkippedZeroCandidates => Some("zero candidate canons"),
        StageDisposition::SkippedValidationFailed => Some("canon validation failed"),
        StageDisposition::SkippedEmptyDocket => Some("empty active docket"),
        StageDisposition::SkippedZeroEvidence => Some("no admissible exhibits"),
        StageDisposition::SkippedAllDismissed => Some("all active cases dismissed"),
        StageDisposition::SkippedNoRetainedCases => Some("zero retained cases for vet"),
        StageDisposition::SkippedAllVetted => Some("all active cases vetted"),
        StageDisposition::SkippedAllCleared => Some("all contested cases cleared by trial"),
        _ => None,
    }
}

/// Writes the `dismiss` provenance line across `dismiss`, `vet`, and `audit` cascade closures.
pub(crate) fn write_dismiss_provenance(
    dismissal: Option<&CaseloadDismissal>,
    disp: StageDisposition,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    if let Some(reason) = skipped_fast_forward_reason(disp) {
        return writeln!(stdout, "  ⊘ dismiss   : (fast-forward: {reason})");
    }
    let suffix = fast_forward_suffix(disp);
    let (dismissed, retained, escalated) = dismissal.map_or((0, 0, 0), |d| {
        (
            d.dismissed_cases.len(),
            d.retained_cases.len(),
            d.escalated_cases.len(),
        )
    });
    let glyph = if retained == 0 && escalated == 0 && disp == StageDisposition::Executed {
        "⊘"
    } else {
        glyph_for(disp)
    };
    writeln!(
        stdout,
        "  {glyph} dismiss   : {dismissed} dismissed, {retained} retained, {escalated} escalated{suffix}"
    )
}

/// Writes the `vet` provenance line across `vet` and `audit` cascade closures.
pub(crate) fn write_vet_provenance(
    vetting: Option<&CaseloadVetting>,
    evidence: Option<&CaseloadEvidence>,
    disp: StageDisposition,
    threshold: f64,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    if let Some(reason) = skipped_fast_forward_reason(disp) {
        return writeln!(stdout, "  ⊘ vet       : (fast-forward: {reason})");
    }
    if disp == StageDisposition::SkippedAbsentVetting {
        let active = evidence.map_or(0, |ev| ev.active_cases.len());
        return writeln!(
            stdout,
            "  ⊘ vet       : skipped (all {active} active case(s) bound directly to audit)"
        );
    }
    let suffix = fast_forward_suffix(disp);
    let (vetted, contested) = vetting.map_or((0, 0), |v| (v.vetted_count(), v.contested_count()));
    let glyph = if vetted == 0 && contested == 0 && disp == StageDisposition::Executed {
        "⊘"
    } else {
        glyph_for(disp)
    };
    writeln!(
        stdout,
        "  {glyph} vet       : {vetted} case(s) vetted, {contested} contested (threshold {threshold:.2}){suffix}"
    )
}

/// Writes the `trial` provenance line across `trial` and `audit` cascade closures.
pub(crate) fn write_trial_provenance(
    trial: Option<&CaseloadTrial>,
    disp: StageDisposition,
    thresholds: crate::caseload::TrialThresholdBand,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    if let Some(reason) = skipped_fast_forward_reason(disp) {
        return writeln!(stdout, "  ⊘ trial     : (fast-forward: {reason})");
    }
    if disp == StageDisposition::SkippedAbsentTrial {
        return writeln!(stdout, "  ⊘ trial     : skipped (not present on caseload)");
    }
    let suffix = fast_forward_suffix(disp);
    let (cleared, failed, escalated) = trial.map_or((0, 0, 0), |t| {
        (
            t.cleared_cases.len(),
            t.failed_cases.len(),
            t.escalated_cases.len(),
        )
    });
    let glyph = if failed > 0 {
        "✗"
    } else if cleared == 0 && escalated == 0 && disp == StageDisposition::Executed {
        "⊘"
    } else {
        glyph_for(disp)
    };
    writeln!(
        stdout,
        "  {glyph} trial     : {cleared} cleared, {failed} failed, {escalated} escalated (clear {:.2} / fail {:.2}){suffix}",
        thresholds.clear_threshold, thresholds.fail_threshold
    )
}

/// Writes the `audit` provenance line for the judicial adjudication closure.
pub(crate) fn write_audit_provenance(
    verdict: Option<&CaseloadVerdict>,
    vetting: Option<&CaseloadVetting>,
    disp: StageDisposition,
    threshold: f64,
    stdout: &mut dyn Write,
) -> std::io::Result<()> {
    match disp {
        StageDisposition::SkippedZeroCandidates => {
            writeln!(
                stdout,
                "  ⊘ audit     : (fast-forward: zero candidate canons)"
            )
        }
        StageDisposition::SkippedValidationFailed => {
            writeln!(
                stdout,
                "  ⊘ audit     : (fast-forward: canon validation failed)"
            )
        }
        StageDisposition::SkippedEmptyDocket => {
            writeln!(
                stdout,
                "  ⊘ audit     : 0 trials scheduled (fast-forward: empty active docket)"
            )
        }
        StageDisposition::SkippedZeroEvidence => {
            writeln!(
                stdout,
                "  ⊘ audit     : 0 trials scheduled (fast-forward: no admissible exhibits)"
            )
        }
        StageDisposition::SkippedAllDismissed => {
            writeln!(
                stdout,
                "  ⊘ audit     : 0 trials scheduled (fast-forward: all active cases dismissed)"
            )
        }
        StageDisposition::SkippedAllVetted => {
            let vetted = verdict.map_or(0, CaseloadVerdict::passed_count);
            writeln!(
                stdout,
                "  ⊘ audit     : {vetted} vetted, 0 trials scheduled (fast-forward: all active cases vetted)"
            )
        }
        StageDisposition::SkippedAllCleared => {
            let passed = verdict.map_or(0, CaseloadVerdict::passed_count);
            writeln!(
                stdout,
                "  ⊘ audit     : {passed} passed, 0 trials scheduled (fast-forward: all contested cases cleared by trial)"
            )
        }
        _ => {
            let suffix = fast_forward_suffix(disp);
            let (passed, failed, total) = verdict.map_or((0, 0, 0), |v| {
                (v.passed_count(), v.failed_count(), v.adjudications.len())
            });
            let trials = vetting.map_or(total, CaseloadVetting::contested_count);
            let glyph = if failed > 0 {
                "✗"
            } else if trials == 0 && disp == StageDisposition::Executed {
                "⊘"
            } else {
                glyph_for(disp)
            };
            writeln!(
                stdout,
                "  {glyph} audit     : {passed} passed, {failed} failed across {trials} trial(s) (threshold {threshold:.2}){suffix}"
            )
        }
    }
}
