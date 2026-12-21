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

//! Data plane models for the `.advisory` namespace (`docs/architecture/nodes/advise.md` §3).

use crate::caseload::InquiryKind;
use serde::{Deserialize, Serialize};

/// Direct risk or conflict identified between the prospective inquiry and governing canons.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct AdvisoryRisk {
    /// Short imperative risk headline.
    pub title: String,
    /// Concrete explanation of the conflict and how to mitigate it.
    pub detail: String,
    /// Verified `"applicable"` `canon_path` identifiers governing this risk (sorted, deduplicated).
    #[serde(default)]
    pub canon_paths: Vec<String>,
}

/// Latent omission, required safeguard, or companion artifact overlooked by the inquiry as written.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct AdvisoryOmission {
    /// Short headline naming the overlooked safeguard, invariant, or companion artifact.
    pub title: String,
    /// Actionable guidance explaining what must be added or updated.
    pub detail: String,
    /// Exact workspace-relative POSIX paths grounded in `.survey` and `references:` (sorted, deduplicated).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artifact_paths: Vec<String>,
    /// Verified `"applicable"` `canon_path` identifiers governing this omission (sorted, deduplicated).
    #[serde(default)]
    pub canon_paths: Vec<String>,
}

/// Single self-contained guidance item within a themed domain guidance cluster.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct AdvisoryGuidanceItem {
    /// Self-contained actionable guidance statement distilling canon invariants, `Exception` clauses, and `Remediation`.
    pub guidance: String,
    /// Verified `"applicable"` `canon_path` identifiers distilled by this item (sorted, deduplicated).
    #[serde(default)]
    pub canon_paths: Vec<String>,
}

/// Theme-clustered domain guidance checklist.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct AdvisoryGuidanceGroup {
    /// Concise domain cluster label (e.g. `"CLI & Configuration"`, `"Architecture & Documentation"`).
    pub theme: String,
    /// Self-contained checklist directives under this domain theme.
    #[serde(default)]
    pub directives: Vec<AdvisoryGuidanceItem>,
}

/// Deterministic grounding and canon-coverage provenance metadata on `.advisory`.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct AdvisoryProvenance {
    /// Sorted list of all `"applicable"` `canon_path`s from `.apprisal` supplied to `advise`.
    #[serde(default)]
    pub applicable_canons: Vec<String>,
    /// Sorted union of all `canon_path`s explicitly cited in `risks`, `omissions`, or `guidance`.
    #[serde(default)]
    pub cited_canons: Vec<String>,
    /// Sorted list of repository identity file paths from `.survey.files` injected into the prompt.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub survey_files: Vec<String>,
    /// Sorted list of deduplicated workspace-relative `references:` paths resolved from the trusted checkout.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grounded_references: Vec<String>,
    /// Sorted list of matched `references:` paths excluded due to aggregate context budget or unreadability.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub omitted_references: Vec<String>,
}

/// Prospective generative advisory brief populated by `advise` (`docs/architecture/nodes/advise.md` §3).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct CaseloadAdvisory {
    /// Concise executive synthesis framing the pre-flight brief.
    #[serde(default)]
    pub summary: String,
    /// Categorical inquiry kind echoed from `.screening.kind`, when populated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inquiry_kind: Option<InquiryKind>,
    /// Direct risks or conflicts where the proposal as written contradicts or endangers governing canons.
    #[serde(default)]
    pub risks: Vec<AdvisoryRisk>,
    /// Latent omissions, companion artifacts, or invariants overlooked by the proposal as written.
    #[serde(default)]
    pub omissions: Vec<AdvisoryOmission>,
    /// Self-contained, theme-clustered domain guidance distilling applicable canons, exceptions, and remediations.
    #[serde(default)]
    pub guidance: Vec<AdvisoryGuidanceGroup>,
    /// Verified `"applicable"` universal PR-hygiene baseline canons intentionally collapsed unless put at risk.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suppressed_baseline_canons: Vec<String>,
    /// Deterministically computed grounding and canon-coverage provenance metadata.
    #[serde(default)]
    pub provenance: AdvisoryProvenance,
}

impl CaseloadAdvisory {
    /// Constructs an empty `.advisory` record for zero-applicable short-circuits.
    pub fn empty(inquiry_kind: Option<InquiryKind>, mut survey_files: Vec<String>) -> Self {
        survey_files.sort();
        survey_files.dedup();
        Self {
            summary: "No applicable canons govern the prospective design intent and target scope."
                .to_string(),
            inquiry_kind,
            risks: Vec::new(),
            omissions: Vec::new(),
            guidance: Vec::new(),
            suppressed_baseline_canons: Vec::new(),
            provenance: AdvisoryProvenance {
                applicable_canons: Vec::new(),
                cited_canons: Vec::new(),
                survey_files,
                grounded_references: Vec::new(),
                omitted_references: Vec::new(),
            },
        }
    }

    /// Constructs an empty `.advisory` record for all-baseline Pass-2 short-circuits
    /// (`0` salient canons, `>= 1` applicable canons suppressed as ambient baseline).
    pub fn all_baseline(
        inquiry_kind: Option<InquiryKind>,
        mut survey_files: Vec<String>,
        mut baseline_canons: Vec<String>,
    ) -> Self {
        survey_files.sort();
        survey_files.dedup();
        baseline_canons.sort();
        baseline_canons.dedup();
        let count = baseline_canons.len();
        Self {
            summary: format!(
                "All {count} applicable canon(s) classified as routine ambient baseline; no salient pre-flight risks or omissions detected."
            ),
            inquiry_kind,
            risks: Vec::new(),
            omissions: Vec::new(),
            guidance: Vec::new(),
            suppressed_baseline_canons: baseline_canons.clone(),
            provenance: AdvisoryProvenance {
                applicable_canons: baseline_canons,
                cited_canons: Vec::new(),
                survey_files,
                grounded_references: Vec::new(),
                omitted_references: Vec::new(),
            },
        }
    }

    /// Returns `true` when zero applicable canons entered advisory synthesis, and `false` otherwise.
    pub fn is_empty_applicable(&self) -> bool {
        self.provenance.applicable_canons.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caseload::Caseload;

    #[test]
    fn test_advisory_round_trip_and_optional_field_omission() {
        let empty = CaseloadAdvisory::empty(
            Some(InquiryKind::ChangeProposal),
            vec!["README.md".to_string(), "Cargo.toml".to_string()],
        );
        assert!(empty.is_empty_applicable());
        assert_eq!(
            empty.provenance.survey_files,
            vec!["Cargo.toml".to_string(), "README.md".to_string()]
        );

        let caseload = Caseload::new().with_advisory(empty.clone());
        let json = serde_json::to_string(&caseload).expect("serialize empty advisory");
        assert!(!json.contains("suppressed_baseline_canons"));
        assert!(!json.contains("grounded_references"));
        assert!(!json.contains("omitted_references"));

        let decoded: Caseload = serde_json::from_str(&json).expect("deserialize empty advisory");
        assert_eq!(decoded.advisory, Some(empty));
    }
}
