#!/bin/sh
set -e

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

# Unified local check script providing parity with GitHub Actions CI.

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd -P)"
cd "$REPO_ROOT"

CHECK_SCRIPTS_ARGS=""
CHECK_ASSETS_ARGS=""

while [ "$#" -gt 0 ]; do
    case "$1" in
        --allow-missing-shellcheck)
            CHECK_SCRIPTS_ARGS="--allow-missing-shellcheck"
            shift
            ;;
        --allow-missing-biome)
            CHECK_ASSETS_ARGS="--allow-missing-biome"
            shift
            ;;
        --no-allow-missing-biome)
            CHECK_ASSETS_ARGS="--no-allow-missing-biome"
            shift
            ;;
        -h|--help)
            cat <<EOF
Usage: $0 [--allow-missing-shellcheck] [--[no-]allow-missing-biome]

Unified local check script providing parity with GitHub Actions CI.

Options:
  --allow-missing-shellcheck  Warn instead of failing when shellcheck is not installed
                              (fallback env: CANON_CLERK_ALLOW_MISSING_SHELLCHECK=1)
  --allow-missing-biome       Warn instead of failing when biome is not installed
                              (fallback env: CANON_CLERK_ALLOW_MISSING_BIOME=1)
  --no-allow-missing-biome    Require biome even if CANON_CLERK_ALLOW_MISSING_BIOME=1
  -h, --help                  Show this help message and exit

Examples:
  ./scripts/check.sh
  ./scripts/check.sh --allow-missing-biome
  CANON_CLERK_ALLOW_MISSING_BIOME=1 ./scripts/check.sh --no-allow-missing-biome
EOF
            exit 0
            ;;
        *)
            echo "Error: Unknown argument '$1'. Run '$0 --help' for valid options." >&2
            exit 2
            ;;
    esac
done

# Ensure standard Rust toolchain paths are included if available
if [ -d "$HOME/.cargo/bin" ]; then
    export PATH="$HOME/.cargo/bin:$PATH"
fi

# Auto-enable optional local build accelerators when installed and not explicitly configured.
# Pass RUSTC_WRAPPER="" or RUSTFLAGS="" to opt out.
if [ -z "${RUSTC_WRAPPER+set}" ] && command -v sccache >/dev/null 2>&1; then
    export RUSTC_WRAPPER=sccache
fi
if [ -z "${RUSTFLAGS+set}" ] && command -v mold >/dev/null 2>&1; then
    export RUSTFLAGS="-C link-arg=-fuse-ld=mold"
fi

# Verify daemon reachability up front so sandboxed runs fail before steps 1-9 instead of stalling in cargo clippy or tempting RUSTC_WRAPPER="" workarounds.
case "${RUSTC_WRAPPER:-}" in
    sccache|*/sccache)
        if ! SCCACHE_ERR="$("$RUSTC_WRAPPER" --show-stats 2>&1 >/dev/null)"; then
            echo "Error: sccache is enabled via RUSTC_WRAPPER='${RUSTC_WRAPPER}' for cross-worktree build caching, but its daemon is unreachable." >&2
            if [ -n "$SCCACHE_ERR" ]; then
                printf '%s\n' "$SCCACHE_ERR" >&2
            fi
            echo "Hint: This commonly happens inside a loopback/network-restricted sandbox." >&2
            echo "      Re-run './scripts/check.sh' outside the sandbox (or ensure the host sccache server is reachable)" >&2
            echo "      rather than clearing RUSTC_WRAPPER, so shared cross-worktree build caching is preserved." >&2
            exit 1
        fi
        if [ -z "${CARGO_INCREMENTAL+set}" ]; then
            export CARGO_INCREMENTAL=0
        fi
        ;;
esac

echo "=== 1/9: Checking License Headers ==="
./scripts/check-license.sh

echo "=== 2/9: Checking File Size Bounds ==="
./scripts/check-file-size.sh

echo "=== 3/9: Checking Canon Corpus Taxonomy ==="
./scripts/check-canons.sh

echo "=== 4/9: Checking Repo & CI Scripts ==="
if [ -n "$CHECK_SCRIPTS_ARGS" ]; then
    ./scripts/check-scripts.sh "$CHECK_SCRIPTS_ARGS"
else
    ./scripts/check-scripts.sh
fi

echo "=== 5/9: Checking JS & CSS Assets (Biome) ==="
if [ -n "$CHECK_ASSETS_ARGS" ]; then
    ./scripts/check-assets.sh "$CHECK_ASSETS_ARGS"
else
    ./scripts/check-assets.sh
fi

echo "=== 6/9: Checking Code Formatting ==="
cargo fmt --all --check

echo "=== 7/9: Running Clippy Lints ==="
cargo clippy --workspace --all-targets --all-features -- -D warnings

echo "=== 8/9: Running Test Suite (CI-env & credential canary) ==="
# Canary: inject GITHUB_ACTIONS=true and a bogus GEMINI_API_KEY so any test leaking
# ambient CI flags or provider credentials fails deterministically in both local and CI runs.
GITHUB_ACTIONS=true GEMINI_API_KEY=canary-unisolated-test-key cargo test --workspace

echo "=== 9/9: Validating Repository Canons ==="
cargo run --locked -- validate --all-canons --max-warnings 0
cargo run --locked -- validate --all-canons --canon 'extended:**' --max-warnings 0

echo ""
echo "=== All Checks Passed Successfully ==="

