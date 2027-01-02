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

//! Core data plane models for the cumulative `Caseload` state container (`.intake`, `.discovery`, `.validation`, `.config`, `.survey`, `.census`, `.sample`, `.probe`, `.screening`, `.apprisal`, `.advisory`, `.classification`, `.docket`, `.evidence`, `.dismissal`, `.vetting`, `.trial`, `.verdict`).

mod advisory;
mod apprisal;
mod census;
mod classification;
mod config;
mod discovery;
mod dismissal;
mod docket;
mod evidence;
mod intake;
mod probe;
mod sample;
mod screening;
mod survey;
mod trial;
mod validation;
mod verdict;
mod vetting;
mod vetting_types;

pub use advisory::{
    AdvisoryGuidanceGroup, AdvisoryGuidanceItem, AdvisoryOmission, AdvisoryProvenance,
    AdvisoryRisk, CaseloadAdvisory,
};
pub use apprisal::{
    ApprisalStatus, CanonApprisalAssessment, CaseloadApprisal, SalienceScores, SalienceStatus,
    SalienceThresholds, normalize_unit_score,
};
pub use census::{
    CaseloadCensus, CensusDirectoryRollup, CensusEntry, CensusEntryKind, CensusInaccessibleEntry,
    CensusInaccessibleReason, DEFAULT_CENSUS_MAX_FILES,
};
pub use classification::{
    CaseloadClassification, DEFAULT_CLASSIFY_THRESHOLD, normalize_classification_score,
};
pub use config::{
    CaseloadConfig, DEFAULT_ADVISE_THINKING_LEVEL, DEFAULT_AUDIT_THINKING_LEVEL,
    DEFAULT_GOOGLE_DISCRIMINATOR_MODEL, DEFAULT_GOOGLE_GENERATOR_MODEL,
    DEFAULT_LOCAL_DISCRIMINATOR_MODEL, DEFAULT_PROBE_THINKING_LEVEL, DEFAULT_PROVIDER,
    DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL, HeuristicNode, LOCAL_PROVIDER, ResolvedNodeConfig,
    TYPESAFE_PROVIDER, ThinkingLevel,
};
pub use discovery::{ActiveExhibits, CaseloadDiscovery, DiscoveryMode};
pub use dismissal::{
    CanonDismissalAssessment, CaseDismissalDisposition, CaseloadDismissal, DismissalReason,
    ExceptionClauseScores, ExhibitDismissalAssessment, ExhibitDisposition,
};
pub use docket::{
    CanonDocketAssessment, CaseloadDocket, ColorabilityStatus, normalize_colorability_score,
};
pub use evidence::{
    AdmissibilityStatus, CaseloadEvidence, ExhibitAssessment, ExhibitChunkAssessment,
    normalize_admissibility_score,
};
pub use intake::{
    CaseloadIntake, CommitMessageContext, ContentOmissionReason, FileArtifact, FileChangeStatus,
    IntakeScope, LinkedIssueContext, PatchOmissionReason, WorkspaceState,
    normalize_commit_messages,
};
pub use probe::{CaseloadProbe, ProbeStatus, ProbeTargetResult};
pub use sample::{
    CaseloadSample, DEFAULT_SAMPLE_MAX_FILE_CHARS, DEFAULT_SAMPLE_MAX_FILES,
    DEFAULT_SAMPLE_MAX_TOTAL_CHARS, DEFAULT_SAMPLE_SEED, SampleDirectoryCoverage, SampleEntry,
    SampleSkipReason, SampleSkippedEntry, SampleStopReason, SampleStrategy,
};
pub use screening::{
    CaseloadScreening, InquiryKind, ScreeningOutcome, ScreeningScores, normalize_screening_score,
};
pub use survey::{
    CaseloadSurvey, DEFAULT_SURVEY_MAX_FILE_CHARS, DEFAULT_SURVEY_MAX_TOTAL_CHARS, SurveyFile,
    SurveyOmissionReason,
};
pub use trial::{
    CanonTrialAssessment, CaseloadTrial, DEFAULT_TRIAL_CLEAR_THRESHOLD,
    DEFAULT_TRIAL_FAIL_THRESHOLD, TrialAnchor, TrialDisposition, TrialEscalationReason,
    TrialOrigin, TrialThresholdBand, canonicalize_trial_anchors, normalize_trial_score,
};
pub use validation::{
    AnnotationLevel, CaseloadValidation, CodeAnnotation, ValidationOutcome, ValidationResult,
    ValidationSubjectKind,
};
pub use verdict::{
    CanonAdjudication, CaseloadVerdict, VerdictStatus, normalize_compliance_score, sort_annotations,
};
pub use vetting::{
    CanonVettingAssessment, CaseloadVetting, ContestedSpan, ExhibitVettingScores,
    VettingRevetOutcome, VettingStatus, canonicalize_contested_spans, normalize_vetting_score,
};

use serde::{Deserialize, Serialize};

/// Current canonical schema version for serialized `Caseload` envelopes.
pub const CASELOAD_SCHEMA_VERSION: &str = "1.0";

fn default_caseload_version() -> String {
    CASELOAD_SCHEMA_VERSION.to_string()
}

/// The central, cumulative state container flowing through the Canon Clerk Caseload DAG.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Caseload {
    /// Schema specification version (always `"1.0"`).
    #[serde(default = "default_caseload_version")]
    pub version: String,
    /// Intake: Tendered change diffs, target path directives, design intent, and PR metadata.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intake: Option<CaseloadIntake>,
    /// Discovery: Matched target files, candidate canons, active exhibits, and trigger intersections.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discovery: Option<CaseloadDiscovery>,
    /// Validation: Candidate canon AST and frontmatter validation results.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub validation: Option<CaseloadValidation>,
    /// Configuration: Resolved default provider and per-node `<provider>:<model>` runtime bindings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config: Option<CaseloadConfig>,
    /// Survey: Bounded deterministic repository-identity context files and policy provenance.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub survey: Option<CaseloadSurvey>,
    /// Census: Deterministic repository directory-tree inventory, rollups, and provenance.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub census: Option<CaseloadCensus>,
    /// Sample: Deterministic bounded text-file sample, coverage, and provenance.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample: Option<CaseloadSample>,
    /// Probe: Live deduplicated provider connectivity and endpoint latency diagnostics.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub probe: Option<CaseloadProbe>,
    /// Screening: Prospective inquiry firewall outcome, kind, and per-dimension scores.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screening: Option<CaseloadScreening>,
    /// Apprisal: Prospective statutory applicability assessments against design intent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apprisal: Option<CaseloadApprisal>,
    /// Advisory: Prospective generative advisory opinion synthesizing applicable canons and references.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub advisory: Option<CaseloadAdvisory>,
    /// Classification: Amortized semantic exhibit classification scores and resolved pipeline projection.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub classification: Option<CaseloadClassification>,
    /// Docket: Macro triage colorability assessments and active docket cases.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub docket: Option<CaseloadDocket>,
    /// Evidence: Micro triage admitted and excluded exhibits per active case.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<CaseloadEvidence>,
    /// Dismissal: Pre-trial procedural dismissal and exemption screening dispositions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dismissal: Option<CaseloadDismissal>,
    /// Vetting: Prima facie merits compliance vetting assessments and vetted/contested case partition.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vetting: Option<CaseloadVetting>,
    /// Trial: Discriminative judgement, localized violation anchors, and canonical manifest feeding `audit`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trial: Option<CaseloadTrial>,
    /// Verdict: Final compliance decrees and line annotations.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<CaseloadVerdict>,
}

impl Default for Caseload {
    fn default() -> Self {
        Self::new()
    }
}

impl Caseload {
    /// Constructs a new empty `Caseload` envelope stamped with schema version `"1.0"`.
    pub fn new() -> Self {
        Self {
            version: CASELOAD_SCHEMA_VERSION.to_string(),
            intake: None,
            discovery: None,
            validation: None,
            config: None,
            survey: None,
            census: None,
            sample: None,
            probe: None,
            screening: None,
            apprisal: None,
            advisory: None,
            classification: None,
            docket: None,
            evidence: None,
            dismissal: None,
            vetting: None,
            trial: None,
            verdict: None,
        }
    }

    /// Returns a new `Caseload` with the `.intake` namespace populated, preserving all other stage fields.
    pub fn with_intake(mut self, intake: CaseloadIntake) -> Self {
        self.intake = Some(intake);
        self
    }

    /// Returns a new `Caseload` with the `.discovery` namespace populated, preserving all other stage fields.
    pub fn with_discovery(mut self, discovery: CaseloadDiscovery) -> Self {
        self.discovery = Some(discovery);
        self
    }

    /// Returns a new `Caseload` with the `.validation` namespace populated, preserving all other stage fields.
    pub fn with_validation(mut self, validation: CaseloadValidation) -> Self {
        self.validation = Some(validation);
        self
    }

    /// Returns a new `Caseload` with the `.config` namespace populated, preserving all other stage fields.
    pub fn with_config(mut self, config: CaseloadConfig) -> Self {
        self.config = Some(config);
        self
    }

    /// Returns a new `Caseload` with the `.survey` namespace populated, preserving all other stage fields.
    pub fn with_survey(mut self, survey: CaseloadSurvey) -> Self {
        self.survey = Some(survey);
        self
    }

    /// Returns a new `Caseload` with the `.census` namespace populated, preserving all other stage fields.
    pub fn with_census(mut self, census: CaseloadCensus) -> Self {
        self.census = Some(census);
        self
    }

    /// Returns a new `Caseload` with the `.sample` namespace populated, preserving all other stage fields.
    pub fn with_sample(mut self, sample: CaseloadSample) -> Self {
        self.sample = Some(sample);
        self
    }

    /// Returns a new `Caseload` with the `.probe` namespace populated, preserving all other stage fields.
    pub fn with_probe(mut self, probe: CaseloadProbe) -> Self {
        self.probe = Some(probe);
        self
    }

    /// Returns a new `Caseload` with the `.screening` namespace populated, preserving all other stage fields.
    pub fn with_screening(mut self, screening: CaseloadScreening) -> Self {
        self.screening = Some(screening);
        self
    }

    /// Returns a new `Caseload` with the `.apprisal` namespace populated, preserving all other stage fields.
    pub fn with_apprisal(mut self, apprisal: CaseloadApprisal) -> Self {
        self.apprisal = Some(apprisal);
        self
    }

    /// Returns a new `Caseload` with the `.advisory` namespace populated, preserving all other stage fields.
    pub fn with_advisory(mut self, advisory: CaseloadAdvisory) -> Self {
        self.advisory = Some(advisory);
        self
    }

    /// Returns a new `Caseload` with the `.classification` namespace populated, preserving all other stage fields.
    pub fn with_classification(mut self, classification: CaseloadClassification) -> Self {
        self.classification = Some(classification);
        self
    }

    /// Returns the effective candidate canons slice in deterministic lexicographical canon-ID
    /// order, preferring `.classification.candidate_canons` when `classify` ran in pipeline mode
    /// and falling back to `.discovery.candidate_canons`.
    /// Returns `None` when neither `.classification.candidate_canons` nor `.discovery` is populated.
    #[must_use]
    pub fn effective_candidate_canons(&self) -> Option<&[String]> {
        if let Some(canons) = self
            .classification
            .as_ref()
            .and_then(|c| c.candidate_canons.as_deref())
        {
            return Some(canons);
        }
        self.discovery
            .as_ref()
            .map(|d| d.candidate_canons.as_slice())
    }

    /// Returns the effective active exhibits, preferring `.classification.active_exhibits`
    /// when `classify` ran in pipeline mode and falling back to `.discovery.active_exhibits`.
    /// Returns `None` when neither `.classification.active_exhibits` nor `.discovery` is populated.
    #[must_use]
    pub fn effective_active_exhibits(&self) -> Option<&ActiveExhibits> {
        if let Some(exhibits) = self
            .classification
            .as_ref()
            .and_then(|c| c.active_exhibits.as_ref())
        {
            return Some(exhibits);
        }
        self.discovery.as_ref().map(|d| &d.active_exhibits)
    }

    /// Returns the effective trigger intersection map with lexicographically ordered canon-ID
    /// keys (`BTreeMap`) and stably ordered exhibit path lists per canon, preferring
    /// `.classification.triggers_join` when `classify` ran in pipeline mode and falling back to
    /// `.discovery.triggers_join`.
    /// Returns `None` when neither `.classification.triggers_join` nor `.discovery` is populated.
    #[must_use]
    pub fn effective_triggers_join(
        &self,
    ) -> Option<&std::collections::BTreeMap<String, Vec<String>>> {
        if let Some(join) = self
            .classification
            .as_ref()
            .and_then(|c| c.triggers_join.as_ref())
        {
            return Some(join);
        }
        self.discovery.as_ref().map(|d| &d.triggers_join)
    }

    /// Returns a new `Caseload` with the `.docket` namespace populated, preserving all other stage fields.
    pub fn with_docket(mut self, docket: CaseloadDocket) -> Self {
        self.docket = Some(docket);
        self
    }

    /// Returns a new `Caseload` with the `.evidence` namespace populated, preserving all other stage fields.
    pub fn with_evidence(mut self, evidence: CaseloadEvidence) -> Self {
        self.evidence = Some(evidence);
        self
    }

    /// Returns a new `Caseload` with the `.dismissal` namespace populated, preserving all other stage fields.
    pub fn with_dismissal(mut self, dismissal: CaseloadDismissal) -> Self {
        self.dismissal = Some(dismissal);
        self
    }

    /// Returns a new `Caseload` with the `.vetting` namespace populated, preserving all other stage fields.
    pub fn with_vetting(mut self, vetting: CaseloadVetting) -> Self {
        self.vetting = Some(vetting);
        self
    }

    /// Returns a new `Caseload` with the `.trial` namespace populated, preserving all other stage fields.
    pub fn with_trial(mut self, trial: CaseloadTrial) -> Self {
        self.trial = Some(trial);
        self
    }

    /// Returns a new `Caseload` with the `.verdict` namespace populated, preserving all other stage fields.
    pub fn with_verdict(mut self, verdict: CaseloadVerdict) -> Self {
        self.verdict = Some(verdict);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod serialization {
        use super::*;

        #[test]
        fn test_empty_caseload_round_trip() {
            let caseload = Caseload::default();
            let json = serde_json::to_string(&caseload).expect("serialize empty caseload");
            assert_eq!(json, r#"{"version":"1.0"}"#);

            let decoded: Caseload =
                serde_json::from_str(&json).expect("deserialize empty caseload");
            assert_eq!(decoded, caseload);
        }
    }

    mod envelope_immutability {
        use super::*;

        #[test]
        fn test_with_intake_preserves_existing_stage_namespaces() {
            let raw_upstream = r#"{
                "version": "1.0",
                "config": {
                    "provider": "google",
                    "nodes": {
                        "docket": { "model": "google:gemini-2.5-flash-lite" }
                    }
                }
            }"#;
            let upstream: Caseload =
                serde_json::from_str(raw_upstream).expect("parse upstream caseload");
            assert!(upstream.config.is_some());
            assert!(upstream.intake.is_none());

            let enriched = upstream.clone().with_intake(CaseloadIntake::default());
            assert!(enriched.intake.is_some());
            assert_eq!(enriched.config, upstream.config);

            let with_disc = enriched
                .clone()
                .with_discovery(CaseloadDiscovery::default());
            assert!(with_disc.discovery.is_some());
            assert_eq!(with_disc.intake, enriched.intake);
            assert_eq!(with_disc.config, enriched.config);

            let with_val = with_disc
                .clone()
                .with_validation(CaseloadValidation::default());
            assert!(with_val.validation.is_some());
            assert_eq!(with_val.discovery, with_disc.discovery);
            assert_eq!(with_val.intake, with_disc.intake);
            assert_eq!(with_val.config, with_disc.config);
        }

        #[test]
        fn test_with_config_and_probe_preserve_existing_namespaces() {
            let branch_a = Caseload::new()
                .with_intake(CaseloadIntake::default())
                .with_discovery(CaseloadDiscovery::default())
                .with_validation(CaseloadValidation::default());

            let with_cfg = branch_a.clone().with_config(CaseloadConfig::default());
            assert_eq!(with_cfg.config, Some(CaseloadConfig::default()));
            assert_eq!(with_cfg.validation, branch_a.validation);
            assert_eq!(with_cfg.discovery, branch_a.discovery);
            assert_eq!(with_cfg.intake, branch_a.intake);

            let healthy_probe = CaseloadProbe {
                targets: vec![
                    ProbeTargetResult {
                        model: DEFAULT_GOOGLE_DISCRIMINATOR_MODEL.to_string(),
                        nodes: vec![
                            HeuristicNode::Apprise,
                            HeuristicNode::Docket,
                            HeuristicNode::Admit,
                            HeuristicNode::Vet,
                        ],
                        thinking_level: None,
                        reasoning_budget: None,
                        status: ProbeStatus::Ok,
                        latency_ms: 85,
                        resolved_model: Some("gemini-decision-1".to_string()),
                        error: None,
                    },
                    ProbeTargetResult {
                        model: DEFAULT_GOOGLE_GENERATOR_MODEL.to_string(),
                        nodes: vec![HeuristicNode::Audit],
                        thinking_level: None,
                        reasoning_budget: None,
                        status: ProbeStatus::Ok,
                        latency_ms: 210,
                        resolved_model: Some("gemini-4-carbon".to_string()),
                        error: None,
                    },
                ],
            };
            assert!(healthy_probe.is_healthy());
            let with_prb = with_cfg.clone().with_probe(healthy_probe.clone());
            assert_eq!(with_prb.probe, Some(healthy_probe));
            assert_eq!(with_prb.config, with_cfg.config);
            assert_eq!(with_prb.validation, with_cfg.validation);
            assert_eq!(with_prb.discovery, with_cfg.discovery);
            assert_eq!(with_prb.intake, with_cfg.intake);
        }

        #[test]
        fn test_with_apprisal_docket_and_verdict_preserve_existing_namespaces() {
            let upstream = Caseload::new()
                .with_intake(CaseloadIntake::default())
                .with_discovery(CaseloadDiscovery::default())
                .with_validation(CaseloadValidation::default())
                .with_config(CaseloadConfig::default());

            let with_app = upstream.clone().with_apprisal(CaseloadApprisal::default());
            assert_eq!(with_app.apprisal, Some(CaseloadApprisal::default()));
            assert_eq!(with_app.config, upstream.config);

            let with_doc = upstream.clone().with_docket(CaseloadDocket::default());
            let with_ev = with_doc.clone().with_evidence(CaseloadEvidence::default());
            let with_vet = with_ev.clone().with_vetting(CaseloadVetting::default());
            let with_verd = with_vet.clone().with_verdict(CaseloadVerdict::default());
            assert_eq!(with_verd.verdict, Some(CaseloadVerdict::default()));
            assert_eq!(with_verd.vetting, with_vet.vetting);
            assert_eq!(with_verd.evidence, with_ev.evidence);
            assert_eq!(with_verd.docket, with_doc.docket);
            assert_eq!(with_verd.config, upstream.config);
        }
    }
}
