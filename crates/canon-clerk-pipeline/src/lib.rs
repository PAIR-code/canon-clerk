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

//! Converging Caseload DAG evaluation stages for Canon Clerk.

pub mod admit;
pub mod advise;
pub mod apprise;
pub mod audit;
pub mod classify;
pub mod dismiss;
pub mod docket;
pub mod screen;
pub mod spans;
pub mod trial;
pub mod vet;

pub(crate) use canon_clerk_core::{canon, caseload, discover, embedded, intake, policy};
pub(crate) use canon_clerk_provider::{concurrency, configure, provider};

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
    DEFAULT_AUDIT_TIMEOUT, ENV_AUDIT_CONCURRENCY, ENV_AUDIT_THRESHOLD, ReferenceOverlayError,
    apply_base_diff_to_references, collect_base_reference_disk_paths, execute_audit,
    materialize_base_diff_exhibits, resolve_canon_reference_paths,
};
pub use classify::{
    ClassifyError, ClassifyOptions, DEFAULT_CLASSIFY_MAX_CONCURRENT_CALLS,
    DEFAULT_CLASSIFY_THRESHOLD, ENV_CLASSIFY_CONCURRENCY, ENV_CLASSIFY_THRESHOLD, execute_classify,
    execute_classify_with_catalog, needs_pipeline_classification,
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
pub use screen::{
    DEFAULT_SCREEN_THRESHOLD, ENV_SCREEN_THRESHOLD, ScreenError, ScreenOptions, execute_screen,
};
pub use spans::{DEFAULT_DIFF_HEAD_LINES, ENV_DIFF_HEAD_LINES, MAX_HEAD_CONTEXT_CHARS};
pub use trial::{
    DEFAULT_TRIAL_MAX_CONCURRENT_CALLS, ENV_TRIAL_CLEAR_THRESHOLD, ENV_TRIAL_CONCURRENCY,
    ENV_TRIAL_FAIL_THRESHOLD, TrialError, TrialOptions, execute_trial,
};
pub use vet::{
    DEFAULT_VET_MAX_CONCURRENT_CALLS, DEFAULT_VET_THRESHOLD, ENV_VET_CONCURRENCY,
    ENV_VET_THRESHOLD, VetError, VetOptions, execute_vet,
};
