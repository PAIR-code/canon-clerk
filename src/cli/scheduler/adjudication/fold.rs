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

//! Deterministic carry-forward verdict folding helpers for the Adjudication Track scheduler.

use crate::caseload::{
    CanonAdjudication, CaseloadTrial, CaseloadVerdict, CaseloadVetting, VerdictStatus,
};

/// Folds vetted prima-facie assessments into a passing [`CaseloadVerdict`] with zero `audit` model calls.
pub(super) fn fold_vetted_to_verdict(
    vetting: &CaseloadVetting,
    audit_threshold: f64,
) -> CaseloadVerdict {
    let adjudications: Vec<CanonAdjudication> = vetting
        .vetted_cases
        .iter()
        .filter_map(|canon_ref| {
            vetting.cases.get(canon_ref).map(|assessment| {
                let compliance_score = assessment.folded_compliance_score();
                CanonAdjudication {
                    canon_path: canon_ref.clone(),
                    compliance_summary: assessment.vetting_summary.clone(),
                    compliance_score,
                    status: VerdictStatus::from_score(compliance_score, audit_threshold),
                    remediation: None,
                    annotations: Vec::new(),
                }
            })
        })
        .collect();
    CaseloadVerdict::from_adjudications(adjudications).with_threshold(audit_threshold)
}

/// Folds vetted prima-facie assessments and `trial`-cleared assessments into a passing
/// [`CaseloadVerdict`] with zero `audit` model calls.
pub(super) fn fold_vetted_and_cleared_to_verdict(
    vetting: Option<&CaseloadVetting>,
    trial: &CaseloadTrial,
    audit_threshold: f64,
) -> CaseloadVerdict {
    let mut adjudications = Vec::new();
    if let Some(vt) = vetting {
        for canon_ref in &vt.vetted_cases {
            if trial.cases.contains_key(canon_ref) {
                continue;
            }
            if let Some(assessment) = vt.cases.get(canon_ref) {
                let compliance_score = assessment.folded_compliance_score();
                adjudications.push(CanonAdjudication {
                    canon_path: canon_ref.clone(),
                    compliance_summary: assessment.vetting_summary.clone(),
                    compliance_score,
                    status: VerdictStatus::from_score(compliance_score, audit_threshold),
                    remediation: None,
                    annotations: Vec::new(),
                });
            }
        }
    }
    for canon_ref in &trial.cleared_cases {
        if let Some(assessment) = trial.cases.get(canon_ref) {
            let compliance_score = assessment.compliant_score.unwrap_or(1.0);
            adjudications.push(CanonAdjudication {
                canon_path: canon_ref.clone(),
                compliance_summary: assessment.trial_summary.clone(),
                compliance_score,
                status: VerdictStatus::from_score(compliance_score, audit_threshold),
                remediation: None,
                annotations: Vec::new(),
            });
        }
    }
    CaseloadVerdict::from_adjudications(adjudications).with_threshold(audit_threshold)
}
