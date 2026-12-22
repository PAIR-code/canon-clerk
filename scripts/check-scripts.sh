#!/bin/sh
set -eu

# Copyright 2026 Google LLC
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#     https://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.

# Deterministically enforces language allowlist, canonical placement, shebangs,
# executable permissions, Apache-2.0 headers (for repo scripts), 500-line
# ceiling, shell/Python syntax, and stdlib-only Python imports for scripts/,
# .github/scripts/, and .agents/skills/*/scripts/.

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd -P)"
MAX_SCRIPT_LINES=500
FAILED=0
CHECKED=0
ALLOW_MISSING_SHELLCHECK="${CANON_CLERK_ALLOW_MISSING_SHELLCHECK:-0}"

while [ "$#" -gt 0 ]; do
    case "$1" in
        --allow-missing-shellcheck)
            ALLOW_MISSING_SHELLCHECK=1
            shift
            ;;
        -h|--help)
            cat <<EOF
Usage: $0 [--allow-missing-shellcheck]

Validates language allowlist, canonical script placement, shebangs, executable
bits, Apache-2.0 headers (scripts/ and .github/scripts/), line-count bounds,
shell syntax/shellcheck, and stdlib-only Python imports across scripts/,
.github/scripts/, and .agents/skills/*/scripts/.

Options:
  --allow-missing-shellcheck  Warn instead of failing when shellcheck is not installed
                              (fallback env: CANON_CLERK_ALLOW_MISSING_SHELLCHECK=1)
  -h, --help                  Show this help message and exit

Examples:
  ./scripts/check-scripts.sh
  ./scripts/check-scripts.sh --allow-missing-shellcheck
  CANON_CLERK_ALLOW_MISSING_SHELLCHECK=1 ./scripts/check.sh
EOF
            exit 0
            ;;
        *)
            echo "Error: Unknown argument '$1'. Run '$0 --help' for valid options." >&2
            exit 2
            ;;
    esac
done

# 1. Canonical script placement across the repository
if command -v git >/dev/null 2>&1 && [ -e "$REPO_ROOT/.git" ]; then
    ALL_SCRIPTS="$(git -C "$REPO_ROOT" ls-files --cached --others --exclude-standard -- '*.sh' '*.py' '*.js' '*.rb' 2>/dev/null || true)"
else
    ALL_SCRIPTS="$(cd "$REPO_ROOT" && find . \( -name '*.sh' -o -name '*.py' -o -name '*.js' -o -name '*.rb' \) ! -path './target/*' ! -path './.git/*' | sed 's|^\./||' || true)"
fi

for file in $ALL_SCRIPTS; do
    full_path="$REPO_ROOT/$file"
    if [ ! -f "$full_path" ]; then
        continue
    fi
    case "$file" in
        scripts/*|.github/scripts/*|.agents/skills/*/scripts/*|src/*|crates/*/src/*|tests/*)
            ;;
        *)
            echo "FAIL: $file (script resides outside canonical directories: scripts/, .github/scripts/, .agents/skills/*/scripts/)" >&2
            FAILED=1
            ;;
    esac
done

# 2. Governed script directories: scripts/, .github/scripts/, and .agents/skills/*/scripts/
if command -v git >/dev/null 2>&1 && [ -e "$REPO_ROOT/.git" ]; then
    GOVERNED_FILES="$(git -C "$REPO_ROOT" ls-files --cached --others --exclude-standard -- scripts .github/scripts '.agents/skills/*/scripts/*' 2>/dev/null || true)"
else
    GOVERNED_FILES="$(cd "$REPO_ROOT" && { find scripts .github/scripts -type f 2>/dev/null || true; find .agents/skills -path '.agents/skills/*/scripts/*' -type f 2>/dev/null || true; })"
fi

HAS_SHELLCHECK=0
if command -v shellcheck >/dev/null 2>&1; then
    HAS_SHELLCHECK=1
elif [ "$ALLOW_MISSING_SHELLCHECK" = "1" ] || [ "$ALLOW_MISSING_SHELLCHECK" = "true" ]; then
    echo "Warning: shellcheck not found on PATH; skipping shellcheck lint (CANON_CLERK_ALLOW_MISSING_SHELLCHECK / --allow-missing-shellcheck)." >&2
else
    echo "FAIL: shellcheck is required for CI parity but was not found on PATH." >&2
    echo "  Install via 'sudo apt-get install shellcheck', 'brew install shellcheck', or 'conda install -c conda-forge shellcheck'." >&2
    echo "  To opt out explicitly, pass '--allow-missing-shellcheck' or set CANON_CLERK_ALLOW_MISSING_SHELLCHECK=1." >&2
    exit 1
fi

for file in $GOVERNED_FILES; do
    full_path="$REPO_ROOT/$file"
    if [ ! -f "$full_path" ]; then
        continue
    fi

    CHECKED=$((CHECKED + 1))

    IS_SKILL_SCRIPT=0
    case "$file" in
        .agents/skills/*/scripts/*)
            IS_SKILL_SCRIPT=1
            ;;
    esac

    # 2a. Extension allowlist
    if [ "$IS_SKILL_SCRIPT" -eq 1 ]; then
        case "$file" in
            *.sh)
                KIND="sh"
                ;;
            *)
                echo "FAIL: $file (unsupported skill script extension; only *.sh is permitted in .agents/skills/*/scripts/ — rename to a POSIX *.sh script)" >&2
                FAILED=1
                continue
                ;;
        esac
    else
        case "$file" in
            *.sh)
                KIND="sh"
                ;;
            *.py)
                KIND="py"
                ;;
            *)
                echo "FAIL: $file (unsupported script extension; only *.sh and *.py are permitted in scripts/ and .github/scripts/)" >&2
                FAILED=1
                continue
                ;;
        esac
    fi

    # 2b. Executable bit
    if [ ! -x "$full_path" ]; then
        echo "FAIL: $file (missing executable permission bit; run chmod +x)" >&2
        FAILED=1
    fi

    # 2c. Approved shebang
    shebang="$(sed -n '1p' "$full_path")"
    if [ "$IS_SKILL_SCRIPT" -eq 1 ]; then
        if [ "$shebang" != "#!/bin/sh" ]; then
            echo "FAIL: $file (invalid skill script shebang '$shebang'; update line 1 to '#!/bin/sh')" >&2
            FAILED=1
        fi
    elif [ "$KIND" = "sh" ]; then
        case "$shebang" in
            "#!/bin/sh"|"#!/usr/bin/env bash")
                ;;
            *)
                echo "FAIL: $file (invalid shebang '$shebang'; expected '#!/bin/sh' or '#!/usr/bin/env bash')" >&2
                FAILED=1
                ;;
        esac
    else
        if [ "$shebang" != "#!/usr/bin/env python3" ]; then
            echo "FAIL: $file (invalid shebang '$shebang'; expected '#!/usr/bin/env python3')" >&2
            FAILED=1
        fi
    fi

    # 2d. Apache-2.0 license header within top 20 lines (repo scripts)
    if [ "$IS_SKILL_SCRIPT" -eq 0 ]; then
        header="$(head -n 20 "$full_path")"
        if ! printf '%s\n' "$header" | grep -Eq '^# Copyright [0-9]{4} Google LLC$'; then
            echo "FAIL: $file (missing Apache-2.0 copyright header in top 20 lines)" >&2
            FAILED=1
        fi
        if ! printf '%s\n' "$header" | grep -Fq '# Licensed under the Apache License, Version 2.0 (the "License");'; then
            echo "FAIL: $file (missing Apache-2.0 license notice in top 20 lines)" >&2
            FAILED=1
        fi
    fi

    # 2e. Line-count ceiling
    line_count="$(wc -l < "$full_path" | tr -d ' ')"
    if [ "$line_count" -gt "$MAX_SCRIPT_LINES" ]; then
        echo "FAIL: $file ($line_count lines exceeds $MAX_SCRIPT_LINES-line ceiling)" >&2
        FAILED=1
    fi

    # 2f. Language-specific syntax and lint checks
    if [ "$KIND" = "sh" ]; then
        if [ "$shebang" = "#!/usr/bin/env bash" ]; then
            if ! bash -n "$full_path"; then
                echo "FAIL: $file (bash syntax check failed)" >&2
                FAILED=1
            fi
        else
            if ! sh -n "$full_path"; then
                echo "FAIL: $file (POSIX sh syntax check failed)" >&2
                FAILED=1
            fi
        fi

        if [ "$HAS_SHELLCHECK" -eq 1 ]; then
            if ! shellcheck "$full_path"; then
                echo "FAIL: $file (shellcheck failed)" >&2
                FAILED=1
            fi
        fi
    else
        if ! python3 "$REPO_ROOT/scripts/check_python_stdlib.py" "$full_path"; then
            FAILED=1
        fi
    fi
done

if [ "$FAILED" -ne 0 ]; then
    echo "" >&2
    echo "Script governance check failed." >&2
    exit 1
fi

echo "Script governance check passed: $CHECKED script(s) validated across scripts/, .github/scripts/, and .agents/skills/*/scripts/."
exit 0
