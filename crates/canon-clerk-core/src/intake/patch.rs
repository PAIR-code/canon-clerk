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

//! In-memory unified diff hunk application primitives shared across intake, discovery, and audit.

use std::fmt;

/// Named-field inputs for applying unified diff hunks to an in-memory base file snapshot.
#[derive(Debug, Clone, Copy)]
pub struct UnifiedPatchInput<'a> {
    /// Complete base file content prior to applying `raw_hunks`.
    pub base_content: &'a str,
    /// Optional normalized UTF-8 POSIX workspace path of the pre-image file (`None` for newly added files, mapped to `/dev/null`).
    pub old_path: Option<&'a str>,
    /// Normalized UTF-8 POSIX workspace path of the post-image file.
    pub new_path: &'a str,
    /// Raw unified diff hunk payload (excluding `---`/`+++` file headers).
    pub raw_hunks: &'a str,
}

/// Failure encountered while parsing or applying a unified diff patch in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnifiedPatchError {
    /// Failed to parse the synthesized unified diff header and hunks.
    ParseFailed(String),
    /// Failed to apply one or more parsed hunks cleanly to `base_content`.
    ApplyFailed(String),
}

impl fmt::Display for UnifiedPatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ParseFailed(detail) => write!(f, "failed to parse unified patch: {detail}"),
            Self::ApplyFailed(detail) => {
                write!(f, "failed to apply hunk(s) to base file: {detail}")
            }
        }
    }
}

impl std::error::Error for UnifiedPatchError {}

/// Applies unified diff hunks to `input.base_content` in memory and returns the reconstructed
/// post-image file content.
///
/// # Errors
///
/// Returns [`UnifiedPatchError::ParseFailed`] if `input.raw_hunks` cannot be parsed as a valid
/// unified diff patch, or [`UnifiedPatchError::ApplyFailed`] if the hunks do not apply cleanly to
/// `input.base_content`.
pub fn apply_unified_patch(input: UnifiedPatchInput<'_>) -> Result<String, UnifiedPatchError> {
    let old_header = input
        .old_path
        .map_or_else(|| "/dev/null".to_string(), |p| format!("a/{p}"));
    let mut full_patch =
        String::with_capacity(input.raw_hunks.len() + old_header.len() + input.new_path.len() + 24);
    full_patch.push_str("--- ");
    full_patch.push_str(&old_header);
    full_patch.push_str("\n+++ b/");
    full_patch.push_str(input.new_path);
    full_patch.push('\n');
    full_patch.push_str(input.raw_hunks);
    if !input.raw_hunks.ends_with('\n') {
        full_patch.push('\n');
    }

    let parsed = diffy::Patch::from_str(&full_patch)
        .map_err(|err| UnifiedPatchError::ParseFailed(err.to_string()))?;

    diffy::apply(input.base_content, &parsed)
        .map_err(|err| UnifiedPatchError::ApplyFailed(err.to_string()))
}

/// Applies unified diff hunks to `input.base_content` in memory, returning `None` if parsing or
/// hunk application fails.
pub fn apply_best_effort_unified_patch(input: UnifiedPatchInput<'_>) -> Option<String> {
    apply_unified_patch(input).ok()
}
