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

//! Canon Clerk: Automated review gate enforcing declarative engineering rule packs.

pub mod bench;
pub mod cli;

pub use canon_clerk_core::{
    canon, caseload, census, discover, embedded, intake, policy, sample, survey, validate,
};
pub use canon_clerk_pipeline::{
    admit, advise, apprise, audit, classify, dismiss, docket, screen, trial, vet,
};
pub use canon_clerk_provider::{configure, github, probe, provider, telemetry};
pub use canon_clerk_report::report;

pub use admit::{
    AdmitError, AdmitOptions, DEFAULT_ADMIT_MAX_CONCURRENT_CALLS, DEFAULT_ADMIT_THRESHOLD,
    ENV_ADMIT_CONCURRENCY, ENV_ADMIT_THRESHOLD, execute_admit,
};
pub use advise::{AdviseError, AdviseOptions, execute_advise};
pub use apprise::{
    AppriseError, AppriseOptions, DEFAULT_APPRISE_MAX_CONCURRENT_CALLS, DEFAULT_APPRISE_THRESHOLD,
    ENV_APPRISE_BATCH_SIZE, ENV_APPRISE_CONCURRENCY, ENV_APPRISE_THRESHOLD, execute_apprise,
};
pub use audit::{
    AuditError, AuditOptions, DEFAULT_AUDIT_MAX_CONCURRENT_CALLS, DEFAULT_AUDIT_THRESHOLD,
    DEFAULT_AUDIT_TIMEOUT, ENV_AUDIT_CONCURRENCY, ENV_AUDIT_THRESHOLD, execute_audit,
    resolve_canon_reference_paths,
};
pub use bench::{
    BenchIoStreams, BenchmarkStage, ConfigConsistencyReport, ConsistencyBenchCli,
    ConsistencyBenchError, ConsistencyBenchFormat, ConsistencyBenchOptions, ConsistencyBenchReport,
    ConsistencyConfigSpec, DEFAULT_BENCHMARK_TRIALS, ENV_BENCH_BATCH_SIZE, ENV_BENCH_CONCURRENCY,
    ENV_BENCH_FORMAT, ENV_BENCH_INCLUDE_STABLE, ENV_BENCH_MODEL, ENV_BENCH_OUTPUT_JSON,
    ENV_BENCH_STAGE, ENV_BENCH_THRESHOLD, ENV_BENCH_TRIALS, HermeticBenchDeps, SubjectConsistency,
    SubjectObservation, TrialSummary, execute_consistency_bench,
    execute_consistency_bench_observed, render_consistency_markdown, run_consistency_bench_cli,
    run_consistency_bench_hermetic,
};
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
pub use canon_clerk_pipeline::spans::{
    DEFAULT_DIFF_HEAD_LINES, ENV_DIFF_HEAD_LINES, MAX_HEAD_CONTEXT_CHARS,
};
pub use caseload::{
    ActiveExhibits, AdmissibilityStatus, AdvisoryGuidanceGroup, AdvisoryGuidanceItem,
    AdvisoryOmission, AdvisoryProvenance, AdvisoryRisk, AnnotationLevel, ApprisalStatus,
    CASELOAD_SCHEMA_VERSION, CanonAdjudication, CanonApprisalAssessment, CanonDismissalAssessment,
    CanonDocketAssessment, CanonTrialAssessment, CanonVettingAssessment, CaseDismissalDisposition,
    Caseload, CaseloadAdvisory, CaseloadApprisal, CaseloadCensus, CaseloadClassification,
    CaseloadConfig, CaseloadDiscovery, CaseloadDismissal, CaseloadDocket, CaseloadEvidence,
    CaseloadIntake, CaseloadProbe, CaseloadSample, CaseloadScreening, CaseloadSurvey,
    CaseloadTrial, CaseloadValidation, CaseloadVerdict, CaseloadVetting, CensusDirectoryRollup,
    CensusEntry, CensusEntryKind, CensusInaccessibleEntry, CensusInaccessibleReason,
    CodeAnnotation, ColorabilityStatus, ContentOmissionReason, ContestedSpan,
    DEFAULT_ADVISE_THINKING_LEVEL, DEFAULT_AUDIT_THINKING_LEVEL, DEFAULT_CENSUS_MAX_FILES,
    DEFAULT_GOOGLE_DISCRIMINATOR_MODEL, DEFAULT_GOOGLE_GENERATOR_MODEL,
    DEFAULT_LOCAL_DISCRIMINATOR_MODEL, DEFAULT_PROBE_THINKING_LEVEL, DEFAULT_PROVIDER,
    DEFAULT_SAMPLE_MAX_FILE_CHARS, DEFAULT_SAMPLE_MAX_FILES, DEFAULT_SAMPLE_MAX_TOTAL_CHARS,
    DEFAULT_SAMPLE_SEED, DEFAULT_SURVEY_MAX_FILE_CHARS, DEFAULT_SURVEY_MAX_TOTAL_CHARS,
    DEFAULT_TRIAL_CLEAR_THRESHOLD, DEFAULT_TRIAL_FAIL_THRESHOLD,
    DEFAULT_TYPESAFE_DISCRIMINATOR_MODEL, DiscoveryMode, DismissalReason, ExceptionClauseScores,
    ExhibitAssessment, ExhibitChunkAssessment, ExhibitDismissalAssessment, ExhibitDisposition,
    ExhibitVettingScores, FileArtifact, FileChangeStatus, HeuristicNode, InquiryKind, IntakeScope,
    LOCAL_PROVIDER, LinkedIssueContext, PatchOmissionReason, ProbeStatus, ProbeTargetResult,
    ResolvedNodeConfig, SalienceScores, SalienceStatus, SalienceThresholds,
    SampleDirectoryCoverage, SampleEntry, SampleSkipReason, SampleSkippedEntry, SampleStopReason,
    SampleStrategy, ScreeningOutcome, ScreeningScores, SurveyFile, SurveyOmissionReason,
    TYPESAFE_PROVIDER, ThinkingLevel, TrialAnchor, TrialDisposition, TrialEscalationReason,
    TrialOrigin, TrialThresholdBand, ValidationOutcome, ValidationResult, ValidationSubjectKind,
    VerdictStatus, VettingRevetOutcome, VettingStatus, WorkspaceState,
    canonicalize_contested_spans, canonicalize_trial_anchors, normalize_admissibility_score,
    normalize_colorability_score, normalize_compliance_score, normalize_screening_score,
    normalize_trial_score, normalize_unit_score, normalize_vetting_score, sort_annotations,
};
pub use census::{
    CensusError, CensusOptions, DEFAULT_CENSUS_MAX_FILES_NONZERO, ENV_CENSUS_MAX_DEPTH,
    ENV_CENSUS_MAX_FILES, execute_census_on_disk, resolve_census_max_depth,
    resolve_census_max_files,
};
pub use classify::{
    ClassifyError, ClassifyOptions, DEFAULT_CLASSIFY_MAX_CONCURRENT_CALLS,
    DEFAULT_CLASSIFY_THRESHOLD, ENV_CLASSIFY_CONCURRENCY, ENV_CLASSIFY_THRESHOLD, execute_classify,
    execute_classify_with_catalog,
};
pub use cli::{
    AdmitArgs, AdmitFormat, AdmitNodeModelArgs, AdviseArgs, AdviseFormat, AdviseNodeModelArgs,
    AllNodeModelArgs, AppriseArgs, AppriseFormat, AppriseNodeModelArgs, AuditArgs, AuditFormat,
    AuditNodeModelArgs, CanonSelectionArgs, CaseloadIoArgs, CensusArgs, CensusFormat, Cli,
    CliError, Commands, ConfigureArgs, ConfigureFormat, DiffContextArgs, DiscoverArgs,
    DiscoverFormat, DocketArgs, DocketFormat, DocketNodeModelArgs, ENV_LOG_FILE, ENV_VERBOSE,
    FilingSourceArgs, GithubCheckArgs, IntakeArgs, OnMissingCredentials, ProbeArgs, ProbeFormat,
    ProviderConfigArgs, ProviderTransportArgs, RejectedUnqualifiedTuningArgs, ResolvedFilingSource,
    SampleArgs, SampleFormat, SampleStrategyArg, ScreenArgs, ScreenFormat, ScreenNodeModelArgs,
    StageDisposition, StderrProgressSink, StderrTelemetryOptions, SurveyArgs, SurveyFormat,
    SurveyPolicyArgs, TrialArgs, TrialFormat, TrialNodeModelArgs, UnqualifiedTuningHints,
    ValidateArgs, ValidateFormat, VetArgs, VetFormat, VetNodeModelArgs, WorkspaceStateArg,
    build_cli_telemetry_sink, init_logging, map_survey_error, open_jsonl_log_sink,
    resolve_log_file_path, resolve_verbose_flag, run, run_admit, run_admit_live_with_telemetry,
    run_admit_with_snapshot_and_provider, run_admit_with_telemetry, run_advise,
    run_advise_live_with_telemetry, run_advise_with_snapshot_and_provider,
    run_advise_with_telemetry, run_apprise, run_apprise_live_with_telemetry,
    run_apprise_with_snapshot_and_provider, run_apprise_with_telemetry, run_audit,
    run_audit_live_with_telemetry, run_audit_with_snapshot_and_provider, run_audit_with_telemetry,
    run_census_with_env_and_telemetry, run_configure, run_configure_with_env,
    run_configure_with_telemetry, run_discover, run_discover_in_workspace,
    run_discover_with_telemetry, run_docket, run_docket_live_with_telemetry,
    run_docket_with_snapshot_and_provider, run_docket_with_telemetry, run_intake,
    run_intake_with_telemetry, run_probe, run_probe_live_with_telemetry,
    run_probe_with_env_and_prober, run_probe_with_telemetry, run_sample_with_env_and_telemetry,
    run_screen, run_screen_live_with_telemetry, run_screen_with_provider, run_survey,
    run_survey_in_workspace, run_survey_with_env_and_telemetry, run_survey_with_telemetry,
    run_trial_live_with_telemetry, run_trial_with_snapshot_and_provider, run_validate,
    run_validate_in_workspace, run_validate_with_telemetry, run_vet, run_vet_live_with_telemetry,
    run_vet_with_snapshot_and_provider, run_vet_with_telemetry,
};
pub use configure::{
    AuthPolicy, ConfigureError, ConfigureOptions, ConfigureScope, DEFAULT_LOCAL_BASE_URL,
    ENV_ADMIT_MODEL, ENV_ADVISE_MODEL, ENV_APPRISE_MODEL, ENV_AUDIT_MODEL, ENV_DOCKET_MODEL,
    ENV_GEMINI_API_KEY, ENV_GEMINI_BASE_URL, ENV_LOCAL_API_KEY, ENV_LOCAL_BASE_URL, ENV_PROVIDER,
    ENV_REASONING_BUDGET, ENV_SCREEN_MODEL, ENV_THINKING_LEVEL, ENV_TYPESAFE_API_KEY,
    ENV_TYPESAFE_BASE_URL, ENV_VET_MODEL, ModelCapability, PROVIDER_CAPABILITIES, ProtocolDriver,
    ProviderAuth, ProviderCapability, ProviderConnection, ProviderProfile, ProviderRegistry,
    StoredConfig, StoredDefaultsConfig, StoredNodeConfig, StoredProviderConfig, execute_configure,
    is_discriminative_model, load_host_config_file, model_capability, normalize_model_specifier,
    parse_thinking_level, provider_capability, resolve_default_config_path, resolve_gemini_api_key,
    resolve_provider_connections,
};
pub use discover::{
    DEFAULT_CANON_GLOB, DEFAULT_IGNORES, DiscoverError, DiscoverOptions, GlobPattern,
    GlobSyntaxError, WorkspaceSnapshot, execute_discover, execute_discover_on_disk,
    is_ignored_path, is_wildcard_pattern, normalize_workspace_path, parse_canon_or_fallback,
    scope_relative_path,
};
pub use dismiss::{
    DEFAULT_DISMISS_CONSTRUCT_PRESENT_THRESHOLD, DEFAULT_DISMISS_DIFF_TRIGGERED_THRESHOLD,
    DEFAULT_DISMISS_EXCEPTION_CLAIM_THRESHOLD, DEFAULT_DISMISS_EXCEPTION_SATISFIED_THRESHOLD,
    DEFAULT_DISMISS_MAX_CONCURRENT_CALLS, DismissError, DismissOptions, ENV_DISMISS_CONCURRENCY,
    execute_dismiss,
};
pub use docket::{
    DEFAULT_DOCKET_MAX_CONCURRENT_CALLS, DEFAULT_DOCKET_THRESHOLD, DocketError, DocketOptions,
    ENV_DOCKET_BATCH_SIZE, ENV_DOCKET_CONCURRENCY, ENV_DOCKET_THRESHOLD, execute_docket,
};
pub use embedded::{
    EXTENDED_CANONS, EmbeddedCanon, STANDARD_CANONS, extended_canons, find_extended_canon,
    find_standard_canon, standard_canons,
};
pub use github::{
    CheckRunConclusion, CheckRunPublisher, CheckRunReport, DEFAULT_GITHUB_API_TIMEOUT,
    DEFAULT_GITHUB_API_URL, DEFAULT_GITHUB_CHECK_NAME, ENV_CANON_CLERK_GITHUB_CHECK_RUN_ID,
    ENV_GH_TOKEN, ENV_GITHUB_API_URL, ENV_GITHUB_EVENT_NAME, ENV_GITHUB_EVENT_PATH,
    ENV_GITHUB_REPOSITORY, ENV_GITHUB_SHA, ENV_GITHUB_TOKEN,
    GITHUB_CHECKS_MAX_ANNOTATIONS_PER_REQUEST, GITHUB_CHECKS_MAX_OUTPUT_CHARS, GithubCheckTarget,
    GithubChecksClient, GithubChecksError, GithubPullRequestEventContext, GithubPullRequestFetcher,
    GithubPullRequestMetadata, GithubPullRequestTarget, PublishedCheckRun,
    ResolvedGithubPullRequest, is_pull_request_target_event, parse_pr_context_from_event_path,
    parse_pr_event_json, resolve_github_check_target, resolve_github_check_target_with_options,
    resolve_github_pr_filing,
};
pub use intake::{IntakeError, IntakeOptions, execute_intake, parse_unified_diff};
pub use policy::{
    DEFAULT_SURVEY_CONTEXT_PATHS, DiscoveredPolicyFiles, POLICY_CHAINS_FILENAME, PolicyAction,
    PolicyError, PolicyFilePathKind, WorkspacePolicySet, classify_policy_file_path,
    detect_nested_policy_files, discover_policy_files_on_disk, is_direct_policy_file_path,
};
pub use probe::{
    DEFAULT_PROBE_TIMEOUT, ENV_PROBE_TIMEOUT_MS, EndpointProber, GeminiDecisionsEndpointProber,
    GeminiEndpointProber, MultiProviderEndpointProber, ProbeError, ProbeOptions,
    TypesafeEndpointProber, execute_probe,
};
pub use provider::{
    DEFAULT_BASE_BACKOFF, DEFAULT_COOLDOWN_SLOT, DEFAULT_GEMINI_BASE_URL,
    DEFAULT_GENERATION_TIMEOUT, DEFAULT_LOCAL_GENERATION_TIMEOUT,
    DEFAULT_LOCAL_MAX_CONCURRENT_CALLS, DEFAULT_MAX_BACKOFF, DEFAULT_MAX_RETRIES,
    DEFAULT_TYPESAFE_BASE_URL, DecisionBudgetProfile, DecisionModelProvider, DecisionRequest,
    DecisionResponse, ENV_MAX_BACKOFF_MS, ENV_MAX_RETRIES, ENV_TIMEOUT_MS, GeminiDecisionProvider,
    GeminiModelProvider, GenerationRequest, GenerationResponse, MultiModelProvider, ProviderError,
    RetryNotification, RetryObserver, RetryPolicy, SharedHttpRequester, StructuredModelProvider,
    TokenUsage, TypesafeDecisionProvider, default_concurrency_for_model, default_timeout_for_model,
};
pub use sample::{
    DEFAULT_SAMPLE_MAX_FILE_CHARS_NONZERO, DEFAULT_SAMPLE_MAX_FILES_NONZERO,
    DEFAULT_SAMPLE_MAX_TOTAL_CHARS_NONZERO, ENV_SAMPLE_MAX_FILE_CHARS, ENV_SAMPLE_MAX_FILES,
    ENV_SAMPLE_MAX_TOTAL_CHARS, ENV_SAMPLE_SEED, ENV_SAMPLE_STRATEGY, SampleError, SampleOptions,
    execute_sample_on_disk, resolve_sample_max_file_chars, resolve_sample_max_files,
    resolve_sample_max_total_chars, resolve_sample_seed, resolve_sample_strategy,
};
pub use screen::{
    DEFAULT_SCREEN_THRESHOLD, ENV_SCREEN_THRESHOLD, ScreenError, ScreenOptions, execute_screen,
};
pub use survey::{
    DEFAULT_SURVEY_MAX_FILE_CHARS_NONZERO, DEFAULT_SURVEY_MAX_TOTAL_CHARS_NONZERO,
    ENV_SURVEY_MAX_FILE_CHARS, ENV_SURVEY_MAX_TOTAL_CHARS, SurveyCeilingKind, SurveyError,
    SurveyOptions, execute_survey_on_disk, resolve_survey_ceiling,
};
pub use telemetry::{
    CompositeTelemetrySink, InstrumentedModelProvider, JsonlWriterSink, NoopTelemetryClock,
    NoopTelemetrySink, PipelineStage, RecordingTelemetrySink, StageScope, SteppingTelemetryClock,
    SystemTelemetryClock, TelemetryClock, TelemetryEvent, TelemetrySession, TelemetrySink,
    format_unix_millis_iso8601,
};
pub use trial::{
    DEFAULT_TRIAL_MAX_CONCURRENT_CALLS, ENV_TRIAL_CLEAR_THRESHOLD, ENV_TRIAL_CONCURRENCY,
    ENV_TRIAL_FAIL_THRESHOLD, TrialError, TrialOptions, execute_trial,
};
pub use validate::{
    ValidateError, ValidateOptions, execute_validate, execute_validate_on_disk, lint_canon_source,
};
pub use vet::{
    DEFAULT_VET_MAX_CONCURRENT_CALLS, DEFAULT_VET_THRESHOLD, ENV_VET_CONCURRENCY,
    ENV_VET_THRESHOLD, VetError, VetOptions, execute_vet,
};

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct BaselineManifest {
        name: String,
        version: String,
    }

    #[test]
    fn test_foundational_serde_serialization() {
        let manifest = BaselineManifest {
            name: "canon-clerk".to_string(),
            version: "0.1.0".to_string(),
        };

        let json = serde_json::to_string(&manifest).expect("serialization must succeed");
        let decoded: BaselineManifest =
            serde_json::from_str(&json).expect("deserialization must succeed");

        assert_eq!(manifest, decoded);
    }
}
