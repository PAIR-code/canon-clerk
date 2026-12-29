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

//! Interactive HTML, SVG, and Markdown audit report rendering for Canon Clerk.

pub mod report;

pub(crate) use canon_clerk_core::caseload;
pub(crate) use canon_clerk_pipeline::{admit, audit, dismiss, docket, vet};
#[cfg(test)]
pub(crate) use canon_clerk_provider::provider;
pub(crate) use canon_clerk_provider::telemetry;
