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

//! Core deterministic domain schema and Branch A stages for Canon Clerk.

pub mod canon;
pub mod caseload;
pub mod census;
pub mod discover;
pub mod embedded;
pub mod intake;
pub mod policy;
pub mod sample;
pub mod survey;
pub mod validate;

pub use canon::{
    Canon, CanonBody, CanonMetadata, CanonParseError, CanonScope, CanonSourceInfo, CanonSourceKind,
    CanonToken, CanonTokenKind, DEFAULT_FALLBACK_ID, DEFAULT_INSPECT_PLANES, DirectiveName,
    DirectiveOccurrence, ExtractedFrontmatter, FrontmatterKeySpan, InspectPlane, InspectToken,
    ParseCanonOptions, RawFrontmatter, SourceSpan, assemble_canon_from_tokens,
    default_trigger_policy_chain, derive_diagnostic_path, derive_exists, derive_id, derive_inspect,
    derive_metadata, derive_references, derive_scope, derive_tags, derive_title,
    derive_trigger_policy_chain, extract_first_heading, extract_first_heading_from_tokens,
    extract_frontmatter, extract_frontmatter_from_tokens, has_directory_traversal,
    id_to_title_case, normalize_canon_content, parse_body, parse_body_from_tokens, parse_canon,
    resolve_source_info, scope_pattern, to_kebab_case, tokenize_canon,
};
pub use caseload::{
    ActiveExhibits, AdmissibilityStatus, AdvisoryGuidanceGroup, AdvisoryGuidanceItem,
    AdvisoryOmission, AdvisoryProvenance, AdvisoryRisk, AnnotationLevel, ApprisalStatus,
    CASELOAD_SCHEMA_VERSION, CanonAdjudication, CanonApprisalAssessment, CanonDismissalAssessment,
    CanonDocketAssessment, CanonVettingAssessment, CaseDismissalDisposition, Caseload,
    CaseloadAdvisory, CaseloadApprisal, CaseloadCensus, CaseloadClassification, CaseloadConfig,
    CaseloadDiscovery, CaseloadDismissal, CaseloadDocket, CaseloadEvidence, CaseloadIntake,
    CaseloadProbe, CaseloadSample, CaseloadScreening, CaseloadSurvey, CaseloadValidation,
    CaseloadVerdict, CaseloadVetting, CensusDirectoryRollup, CensusEntry, CensusEntryKind,
    CensusInaccessibleEntry, CensusInaccessibleReason, CodeAnnotation, ColorabilityStatus,
    ContentOmissionReason, ContestedSpan, DEFAULT_ADVISE_THINKING_LEVEL,
    DEFAULT_AUDIT_THINKING_LEVEL, DEFAULT_CENSUS_MAX_FILES, DEFAULT_GOOGLE_DISCRIMINATOR_MODEL,
    DEFAULT_GOOGLE_GENERATOR_MODEL, DEFAULT_LOCAL_DISCRIMINATOR_MODEL,
    DEFAULT_PROBE_THINKING_LEVEL, DEFAULT_PROVIDER, DEFAULT_SAMPLE_MAX_FILE_CHARS,
    DEFAULT_SAMPLE_MAX_FILES, DEFAULT_SAMPLE_MAX_TOTAL_CHARS, DEFAULT_SAMPLE_SEED,
    DEFAULT_SURVEY_MAX_FILE_CHARS, DEFAULT_SURVEY_MAX_TOTAL_CHARS,
    DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL, DiscoveryMode, DismissalReason, ExceptionClauseScores,
    ExhibitAssessment, ExhibitChunkAssessment, ExhibitDismissalAssessment, ExhibitDisposition,
    ExhibitVettingScores, FileArtifact, FileChangeStatus, HeuristicNode, InquiryKind, IntakeScope,
    LOCAL_PROVIDER, LinkedIssueContext, PatchOmissionReason, ProbeStatus, ProbeTargetResult,
    ResolvedNodeConfig, SalienceScores, SalienceStatus, SalienceThresholds,
    SampleDirectoryCoverage, SampleEntry, SampleSkipReason, SampleSkippedEntry, SampleStopReason,
    SampleStrategy, ScreeningOutcome, ScreeningScores, SurveyFile, SurveyOmissionReason,
    TYPESAFE_PROVIDER, ThinkingLevel, ValidationOutcome, ValidationResult, ValidationSubjectKind,
    VerdictStatus, VettingRevetOutcome, VettingStatus, WorkspaceState,
    canonicalize_contested_spans, normalize_admissibility_score, normalize_colorability_score,
    normalize_compliance_score, normalize_screening_score, normalize_unit_score,
    normalize_vetting_score, sort_annotations,
};
pub use census::{
    CensusError, CensusOptions, DEFAULT_CENSUS_MAX_FILES_NONZERO, ENV_CENSUS_MAX_DEPTH,
    ENV_CENSUS_MAX_FILES, execute_census_on_disk, resolve_census_max_depth,
    resolve_census_max_files,
};
pub use discover::{
    DEFAULT_CANON_GLOB, DEFAULT_IGNORES, DiscoverError, DiscoverOptions, GlobPattern,
    GlobSyntaxError, WorkspaceSnapshot, execute_discover, execute_discover_on_disk,
    is_ignored_path, is_wildcard_pattern, materialize_target_files, normalize_workspace_path,
    parse_canon_or_fallback, resolve_raw_file_head, resolve_scannable_file_content,
    scope_relative_path,
};
pub use embedded::{
    EXTENDED_CANONS, EmbeddedCanon, STANDARD_CANONS, extended_canons, find_extended_canon,
    find_standard_canon, standard_canons,
};
pub use intake::{
    IntakeError, IntakeOptions, UnifiedPatchError, UnifiedPatchInput,
    apply_best_effort_unified_patch, apply_unified_patch, execute_intake, parse_unified_diff,
};
pub use policy::{
    DEFAULT_SURVEY_CONTEXT_PATHS, DiscoveredPolicyFiles, POLICY_CHAINS_FILENAME, PolicyAction,
    PolicyError, PolicyFilePathKind, WorkspacePolicySet, classify_policy_file_path,
    detect_nested_policy_files, discover_policy_files_on_disk, is_direct_policy_file_path,
};
pub use sample::{
    DEFAULT_SAMPLE_MAX_FILE_CHARS_NONZERO, DEFAULT_SAMPLE_MAX_FILES_NONZERO,
    DEFAULT_SAMPLE_MAX_TOTAL_CHARS_NONZERO, ENV_SAMPLE_MAX_FILE_CHARS, ENV_SAMPLE_MAX_FILES,
    ENV_SAMPLE_MAX_TOTAL_CHARS, ENV_SAMPLE_SEED, ENV_SAMPLE_STRATEGY, SampleError, SampleOptions,
    execute_sample_on_disk, resolve_sample_max_file_chars, resolve_sample_max_files,
    resolve_sample_max_total_chars, resolve_sample_seed, resolve_sample_strategy,
};
pub use survey::{
    DEFAULT_SURVEY_MAX_FILE_CHARS_NONZERO, DEFAULT_SURVEY_MAX_TOTAL_CHARS_NONZERO,
    ENV_SURVEY_MAX_FILE_CHARS, ENV_SURVEY_MAX_TOTAL_CHARS, SurveyCeilingKind, SurveyError,
    SurveyOptions, execute_survey_on_disk, resolve_survey_ceiling,
};
pub use validate::{
    ValidateError, ValidateOptions, execute_validate, execute_validate_on_disk, lint_canon_source,
};
