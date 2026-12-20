#!/bin/sh
set -eu

# Copyright 2026 Google LLC
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#     http://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.

# Installs and SHA-256-verifies the pinned standalone Biome CLI binary (Linux x86_64).

BIOME_VERSION="2.6.11"
BIOME_SHA256="c94c3ec02725db5bbeef2904990238f0321e8ba7c6a9f98b94f294719b0d3173"
BIOME_URL="https://github.com/biomejs/biome/releases/download/%40biomejs%2Fbiome%40${BIOME_VERSION}/biome-linux-x64"
INSTALL_DIR="${BIOME_INSTALL_DIR:-$HOME/.local/bin}"

while [ "$#" -gt 0 ]; do
    case "$1" in
        --install-dir)
            if [ "$#" -lt 2 ]; then
                echo "Error: --install-dir requires a directory path. Run '$0 --help' for usage." >&2
                exit 2
            fi
            INSTALL_DIR="$2"
            shift 2
            ;;
        -h|--help)
            cat <<EOF
Usage: $0 [--install-dir <dir>]

Downloads (if absent) and verifies the pinned Biome ${BIOME_VERSION} standalone binary
against its SHA-256 checksum. When GITHUB_PATH is set, appends the install directory
to GITHUB_PATH for subsequent CI workflow steps.

Options:
  --install-dir <dir>  Target installation directory (default: \$HOME/.local/bin;
                       fallback env: BIOME_INSTALL_DIR)
  -h, --help           Show this help message and exit

Examples:
  ./scripts/install-biome.sh
  ./scripts/install-biome.sh --install-dir "\$HOME/.local/bin"
  BIOME_INSTALL_DIR=/tmp/bin ./scripts/install-biome.sh
EOF
            exit 0
            ;;
        *)
            echo "Error: Unknown argument '$1'. Run '$0 --help' for valid options." >&2
            exit 2
            ;;
    esac
done

BIN="$INSTALL_DIR/biome"

if ! command -v sha256sum >/dev/null 2>&1; then
    echo "FAIL: sha256sum is required to verify Biome ${BIOME_VERSION} but was not found on PATH." >&2
    exit 1
fi

if [ ! -f "$BIN" ] && ! command -v curl >/dev/null 2>&1; then
    echo "FAIL: curl is required to download Biome ${BIOME_VERSION} but was not found on PATH." >&2
    exit 1
fi

mkdir -p "$INSTALL_DIR"

if [ ! -f "$BIN" ]; then
    curl -fsSL "$BIOME_URL" -o "$BIN"
fi

if ! printf '%s  %s\n' "$BIOME_SHA256" "$BIN" | sha256sum --check - >&2; then
    echo "FAIL: SHA-256 checksum verification failed for $BIN (expected ${BIOME_SHA256})." >&2
    rm -f "$BIN"
    exit 1
fi

if [ ! -x "$BIN" ]; then
    chmod +x "$BIN"
fi

if [ -n "${GITHUB_PATH:-}" ]; then
    echo "$INSTALL_DIR" >> "$GITHUB_PATH"
fi

echo "Biome ${BIOME_VERSION} verified at $BIN" >&2
exit 0
