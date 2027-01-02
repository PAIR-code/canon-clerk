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

//! Filesystem path resolution and POSIX permission verification for host `config.json`.

use super::ConfigureError;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Resolves the canonical user-level configuration file path outside the workspace:
/// - `$XDG_CONFIG_HOME/canon-clerk/config.json` when `XDG_CONFIG_HOME` is set and non-empty
/// - `$HOME/.config/canon-clerk/config.json` on Unix / macOS
/// - `%APPDATA%\canon-clerk\config.json` on Windows
///
/// Returns `None` when none of `XDG_CONFIG_HOME`, `HOME`, or `APPDATA` are set to a non-empty value.
pub fn resolve_default_config_path(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    if let Some(xdg) = env
        .get("XDG_CONFIG_HOME")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        return Some(PathBuf::from(xdg).join("canon-clerk").join("config.json"));
    }

    if let Some(home) = env.get("HOME").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        return Some(
            PathBuf::from(home)
                .join(".config")
                .join("canon-clerk")
                .join("config.json"),
        );
    }

    if let Some(appdata) = env
        .get("APPDATA")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        return Some(
            PathBuf::from(appdata)
                .join("canon-clerk")
                .join("config.json"),
        );
    }

    None
}

pub(super) fn is_path_inside_workspace(config_path: &Path, workspace_root: &Path) -> bool {
    let canonical_ws =
        fs::canonicalize(workspace_root).unwrap_or_else(|_| workspace_root.to_path_buf());
    let canonical_cfg = fs::canonicalize(config_path).unwrap_or_else(|_| config_path.to_path_buf());
    canonical_cfg.starts_with(&canonical_ws)
}

#[cfg(unix)]
pub(super) fn verify_posix_permissions(config_path: &Path) -> Result<(), ConfigureError> {
    use std::os::unix::fs::PermissionsExt;

    let metadata =
        fs::metadata(config_path).map_err(|err| ConfigureError::MalformedConfigFile {
            path: config_path.display().to_string(),
            message: err.to_string(),
        })?;
    let mode = metadata.permissions().mode() & 0o777;
    if (mode & 0o077) != 0 {
        return Err(ConfigureError::InsecureConfigPermissions {
            path: config_path.display().to_string(),
            mode_octal: format!("0o{mode:03o}"),
        });
    }
    Ok(())
}

#[cfg(not(unix))]
pub(super) fn verify_posix_permissions(_config_path: &Path) -> Result<(), ConfigureError> {
    Ok(())
}
