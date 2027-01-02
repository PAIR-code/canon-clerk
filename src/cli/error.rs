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

//! Standardized POSIX CLI error type carrying exit codes (`1` runtime/predicate, `2` usage/input).

use std::fmt;

/// Structured CLI error carrying a standardized POSIX exit code (`1` runtime/predicate, `2` usage/input).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliError {
    pub(crate) exit_code: i32,
    pub(crate) message: String,
    silent: bool,
}

impl CliError {
    /// Constructs a usage or input error that terminates with exit code `2`.
    pub fn usage(message: impl Into<String>) -> Self {
        Self {
            exit_code: 2,
            message: message.into(),
            silent: false,
        }
    }

    /// Constructs a runtime execution error that terminates with exit code `1`.
    pub fn runtime(message: impl Into<String>) -> Self {
        Self {
            exit_code: 1,
            message: message.into(),
            silent: false,
        }
    }

    /// Constructs a silent non-zero exit (used for `-q` / `--quiet` predicate mode).
    pub fn silent(exit_code: i32) -> Self {
        Self {
            exit_code,
            message: String::new(),
            silent: true,
        }
    }

    /// Returns the shell exit code associated with this error.
    pub fn exit_code(&self) -> i32 {
        self.exit_code
    }

    /// Returns `true` if this error should exit without printing an `error:` prefix to stderr.
    pub fn is_silent(&self) -> bool {
        self.silent
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for CliError {}
