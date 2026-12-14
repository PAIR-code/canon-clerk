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

# Deterministically lints and formats repository JS and CSS assets via Biome.

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd -P)"
ALLOW_MISSING_BIOME="${CANON_CLERK_ALLOW_MISSING_BIOME:-0}"

while [ "$#" -gt 0 ]; do
    case "$1" in
        --allow-missing-biome)
            ALLOW_MISSING_BIOME=1
            shift
            ;;
        --no-allow-missing-biome)
            ALLOW_MISSING_BIOME=0
            shift
            ;;
        -h|--help)
            cat <<EOF
Usage: $0 [--[no-]allow-missing-biome]

Runs deterministic JS and CSS linting and formatting checks via Biome.

Options:
  --allow-missing-biome     Warn instead of failing when biome is not installed
                            (fallback env: CANON_CLERK_ALLOW_MISSING_BIOME=1)
  --no-allow-missing-biome  Require biome even if CANON_CLERK_ALLOW_MISSING_BIOME=1
  -h, --help                Show this help message and exit

Examples:
  ./scripts/check-assets.sh
  ./scripts/check-assets.sh --allow-missing-biome
  CANON_CLERK_ALLOW_MISSING_BIOME=1 ./scripts/check-assets.sh --no-allow-missing-biome
EOF
            exit 0
            ;;
        *)
            echo "Error: Unknown argument '$1'. Run '$0 --help' for valid options." >&2
            exit 2
            ;;
    esac
done

if ! command -v biome >/dev/null 2>&1; then
    if [ "$ALLOW_MISSING_BIOME" = "1" ] || [ "$ALLOW_MISSING_BIOME" = "true" ]; then
        echo "Warning: biome not found on PATH; skipping JS/CSS asset check (CANON_CLERK_ALLOW_MISSING_BIOME / --allow-missing-biome)." >&2
        exit 0
    fi
    echo "FAIL: biome is required for CI parity but was not found on PATH." >&2
    echo "  Install via 'brew install biome', download a standalone binary from https://github.com/biomejs/biome/releases, or run 'cargo install --locked biome_cli'." >&2
    echo "  To opt out explicitly, pass '--allow-missing-biome' or set CANON_CLERK_ALLOW_MISSING_BIOME=1." >&2
    exit 1
fi

cd "$REPO_ROOT"
biome check --error-on-warnings >&2
echo "Asset check passed: JS/CSS files satisfy Biome lint and formatting rules." >&2
exit 0
