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

# Validates Apache-2.0 license headers across all Rust, JS, and CSS source files.

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd -P)"
FAILED=0
CHECKED=0

RS_EXPECTED_LINE_1="// Copyright 2026 Google LLC"
RS_EXPECTED_LINE_3="// Licensed under the Apache License, Version 2.0 (the \"License\");"

BLOCK_EXPECTED_LINE_1="/**"
BLOCK_EXPECTED_LINE_2=" * @license"
BLOCK_EXPECTED_LINE_3=" * Copyright 2026 Google LLC"
BLOCK_EXPECTED_LINE_5=" * Licensed under the Apache License, Version 2.0 (the \"License\");"

check_line() {
    cl_file="$1"
    cl_line_num="$2"
    cl_actual="$3"
    cl_expected="$4"

    if [ "$cl_actual" != "$cl_expected" ]; then
        echo "FAIL: $cl_file" >&2
        echo "  Expected line $cl_line_num: '$cl_expected'" >&2
        echo "  Actual line $cl_line_num:   '$cl_actual'" >&2
        FAILED=1
        return 1
    fi
    return 0
}

# Collect all tracked or untracked .rs, .js, and .css files, ignoring target/ and ignored patterns
if command -v git >/dev/null 2>&1 && [ -e "$REPO_ROOT/.git" ]; then
    SOURCE_FILES="$(git -C "$REPO_ROOT" ls-files --cached --others --exclude-standard -- '*.rs' '*.js' '*.css')"
else
    set --
    for dir in src crates tests; do
        if [ -d "$REPO_ROOT/$dir" ]; then
            set -- "$@" "$dir"
        fi
    done
    if [ "$#" -gt 0 ]; then
        SOURCE_FILES="$(cd "$REPO_ROOT" && find "$@" \( -name '*.rs' -o -name '*.js' -o -name '*.css' \))"
    else
        SOURCE_FILES=""
    fi
fi

if [ -z "$SOURCE_FILES" ]; then
    echo "No Rust, JS, or CSS source files found to check."
    exit 0
fi

for file in $SOURCE_FILES; do
    full_path="$REPO_ROOT/$file"
    if [ ! -f "$full_path" ]; then
        continue
    fi

    CHECKED=$((CHECKED + 1))

    case "$file" in
        *.rs)
            line1="$(sed -n '1p' "$full_path")"
            line3="$(sed -n '3p' "$full_path")"

            check_line "$file" 1 "$line1" "$RS_EXPECTED_LINE_1" || continue
            check_line "$file" 3 "$line3" "$RS_EXPECTED_LINE_3" || continue
            ;;
        *.js|*.css)
            line1="$(sed -n '1p' "$full_path")"
            line2="$(sed -n '2p' "$full_path")"
            line3="$(sed -n '3p' "$full_path")"
            line5="$(sed -n '5p' "$full_path")"

            check_line "$file" 1 "$line1" "$BLOCK_EXPECTED_LINE_1" || continue
            check_line "$file" 2 "$line2" "$BLOCK_EXPECTED_LINE_2" || continue
            check_line "$file" 3 "$line3" "$BLOCK_EXPECTED_LINE_3" || continue
            check_line "$file" 5 "$line5" "$BLOCK_EXPECTED_LINE_5" || continue

            if ! head -n 20 "$full_path" | grep -Fqx ' */'; then
                echo "FAIL: $file" >&2
                echo "  Expected closing ' */' for license block within top 20 lines" >&2
                FAILED=1
                continue
            fi
            ;;
        *)
            ;;
    esac
done

if [ "$FAILED" -ne 0 ]; then
    echo "" >&2
    echo "License header validation failed: one or more source files (Rust/JS/CSS) are missing required Apache-2.0 headers." >&2
    exit 1
fi

echo "License check passed: $CHECKED source file(s) (Rust/JS/CSS) contain valid Apache-2.0 headers."
exit 0

