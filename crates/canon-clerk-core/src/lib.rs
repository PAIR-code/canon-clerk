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

//! Core deterministic domain schema and intake primitives for Canon Clerk.

pub mod caseload;
pub mod intake;

pub use caseload::{
    ActiveExhibits, AdmissibilityStatus, AdvisoryGuidanceGroup, AdvisoryGuidanceItem,
    AdvisoryOmission, AdvisoryProvenance, AdvisoryRisk, AnnotationLevel, ApprisalStatus,
    CASELOAD_SCHEMA_VERSION, CanonAdjudication, CanonApprisalAssessment, CanonDocketAssessment,
    CanonVettingAssessment, Caseload, CaseloadAdvisory, CaseloadApprisal, CaseloadClassification,
    CaseloadConfig, CaseloadDiscovery, CaseloadDocket, CaseloadEvidence, CaseloadIntake,
    CaseloadProbe, CaseloadScreening, CaseloadSurvey, CaseloadValidation, CaseloadVerdict,
    CaseloadVetting, CodeAnnotation, ColorabilityStatus, ContentOmissionReason, ContestedSpan,
    DEFAULT_ADVISE_THINKING_LEVEL, DEFAULT_AUDIT_THINKING_LEVEL,
    DEFAULT_GOOGLE_DISCRIMINATOR_MODEL, DEFAULT_GOOGLE_GENERATOR_MODEL,
    DEFAULT_LOCAL_DISCRIMINATOR_MODEL, DEFAULT_PROBE_THINKING_LEVEL, DEFAULT_PROVIDER,
    DEFAULT_SURVEY_MAX_FILE_CHARS, DEFAULT_SURVEY_MAX_TOTAL_CHARS,
    DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL, DiscoveryMode, ExhibitAssessment, ExhibitChunkAssessment,
    ExhibitVettingScores, FileArtifact, FileChangeStatus, HeuristicNode, InquiryKind, IntakeScope,
    LOCAL_PROVIDER, LinkedIssueContext, PatchOmissionReason, ProbeStatus, ProbeTargetResult,
    ResolvedNodeConfig, SalienceScores, SalienceStatus, SalienceThresholds, ScreeningOutcome,
    ScreeningScores, SurveyFile, SurveyOmissionReason, TYPESAFE_PROVIDER, ThinkingLevel,
    ValidationOutcome, ValidationResult, ValidationSubjectKind, VerdictStatus, VettingStatus,
    WorkspaceState, canonicalize_contested_spans, normalize_admissibility_score,
    normalize_colorability_score, normalize_compliance_score, normalize_screening_score,
    normalize_unit_score, normalize_vetting_score, sort_annotations,
};
pub use intake::{IntakeError, IntakeOptions, execute_intake, parse_unified_diff};
