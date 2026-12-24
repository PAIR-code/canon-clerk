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

# Deterministically enforces canons/ (standard/ and extended/) and .canons/ directory hygiene,
# disjoint domain allowlists, controlled tags vocabulary, internal tag coupling,
# and README.md domain parity.

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd -P)"
EMBEDDED_ROOT="$REPO_ROOT/canons"
STANDARD_DIR="$EMBEDDED_ROOT/standard"
EXTENDED_DIR="$EMBEDDED_ROOT/extended"
LOCAL_CANONS_DIR="$REPO_ROOT/.canons"
README_FILE="$REPO_ROOT/README.md"

# Canonical allowlist of default-on canons/standard/<domain>/ directories (1-to-1 with standard:<domain>/<slug>)
ALLOWED_STANDARD_DOMAINS="
agent-orientation
agent-skills
api-design
architecture
build-systems
canon-authoring
cli
code-comments
concurrency
configuration
git-workflow
living-specs
naming
parser-design
repo-governance
security
semantic-classes
shell-scripts
static-analysis
testing
versioning
"

# Canonical allowlist of opt-in canons/extended/<domain>/ directories (1-to-1 with extended:<domain>/<slug>)
ALLOWED_EXTENDED_DOMAINS="
agent-scripts
conventional-commits
diataxis
epistemic-rigor
openspec
prompt-engineering
readme-authoring
technical-prose
visual-identity
"

# Curated cross-cutting / stack tags permitted in addition to domain tags and 'internal'
ALLOWED_CROSS_TAGS="
ci
monorepo
typescript
"

ALLOWED_TAGS="$ALLOWED_STANDARD_DOMAINS
$ALLOWED_EXTENDED_DOMAINS
internal
$ALLOWED_CROSS_TAGS"

FAILED=0
CHECKED=0

in_list() {
    needle="$1"
    haystack="$2"
    for item in $haystack; do
        if [ "$item" = "$needle" ]; then
            return 0
        fi
    done
    return 1
}

# Extract normalized tags from YAML frontmatter (supports inline [a, b], block list, or scalar).
extract_tags() {
    awk '
        BEGIN { in_fm = 0; in_tags = 0; fm_done = 0 }
        NR == 1 && /^---[[:space:]]*$/ { in_fm = 1; next }
        in_fm && /^---[[:space:]]*$/ { fm_done = 1; exit }
        !in_fm { exit }

        in_tags {
            if (/^[[:space:]]*-[[:space:]]*/) {
                val = $0
                sub(/^[[:space:]]*-[[:space:]]*/, "", val)
                sub(/[[:space:]]*#.*$/, "", val)
                gsub(/^[[:space:]"'"'"']+|[[:space:]"'"'"']+$/, "", val)
                if (val != "") print val
                next
            } else if (/^[[:space:]]*$/) {
                next
            } else {
                in_tags = 0
            }
        }

        /^tags:[[:space:]]*/ {
            rest = $0
            sub(/^tags:[[:space:]]*/, "", rest)
            sub(/[[:space:]]*#.*$/, "", rest)
            gsub(/^[[:space:]]+|[[:space:]]+$/, "", rest)
            if (rest == "") {
                in_tags = 1
            } else if (substr(rest, 1, 1) == "[") {
                gsub(/^\[|\][[:space:]]*$/, "", rest)
                n = split(rest, arr, ",")
                for (i = 1; i <= n; i++) {
                    val = arr[i]
                    gsub(/^[[:space:]"'"'"']+|[[:space:]"'"'"']+$/, "", val)
                    if (val != "") print val
                }
            } else {
                gsub(/^["'"'"']+|["'"'"']+$/, "", rest)
                if (rest != "") print rest
            }
            next
        }
    ' "$1"
}

if [ ! -d "$EMBEDDED_ROOT" ]; then
    echo "FAIL: canons/ directory does not exist at $EMBEDDED_ROOT" >&2
    exit 1
fi

if [ ! -d "$STANDARD_DIR" ]; then
    echo "FAIL: canons/standard/ directory does not exist at $STANDARD_DIR" >&2
    exit 1
fi

if [ ! -d "$EXTENDED_DIR" ]; then
    echo "FAIL: canons/extended/ directory does not exist at $EXTENDED_DIR" >&2
    exit 1
fi

if [ ! -f "$EMBEDDED_ROOT/file-types.yaml" ]; then
    echo "FAIL: canons/file-types.yaml does not exist at $EMBEDDED_ROOT/file-types.yaml" >&2
    exit 1
fi

if [ ! -f "$EMBEDDED_ROOT/semantic-classes.yaml" ]; then
    echo "FAIL: canons/semantic-classes.yaml does not exist at $EMBEDDED_ROOT/semantic-classes.yaml" >&2
    exit 1
fi

if [ ! -d "$LOCAL_CANONS_DIR" ]; then
    echo "FAIL: .canons/ directory does not exist at $LOCAL_CANONS_DIR" >&2
    exit 1
fi

# 0a. Verify top-level canons/ contains only standard/, extended/, file-types.yaml, semantic-classes.yaml, and optional README.md
for entry in "$EMBEDDED_ROOT"/* "$EMBEDDED_ROOT"/.*; do
    base="$(basename "$entry")"
    case "$base" in
        .|..|'*'|'.*') continue ;;
    esac
    if [ ! -e "$entry" ]; then
        continue
    fi
    case "$base" in
        standard|extended)
            if [ ! -d "$entry" ]; then
                echo "FAIL: canons/$base must be a directory" >&2
                FAILED=1
            fi
            ;;
        file-types.yaml|semantic-classes.yaml|README.md)
            if [ ! -f "$entry" ]; then
                echo "FAIL: canons/$base must be a regular file" >&2
                FAILED=1
            fi
            ;;
        *)
            echo "FAIL: Unexpected entry canons/$base (expected standard/, extended/, file-types.yaml, semantic-classes.yaml, or README.md)" >&2
            FAILED=1
            ;;
    esac
done

# 0b. Verify canons/standard/ and canons/extended/ domain allowlists are strictly disjoint (SPEC.md §3.1)
for dir in $ALLOWED_STANDARD_DOMAINS; do
    if in_list "$dir" "$ALLOWED_EXTENDED_DOMAINS"; then
        echo "FAIL: Domain '$dir' appears in both ALLOWED_STANDARD_DOMAINS and ALLOWED_EXTENDED_DOMAINS (domains must be disjoint)" >&2
        FAILED=1
    fi
done

check_embedded_realm() {
    realm_dir="$1"
    realm_name="$2"
    allowed_domains="$3"

    # 1. Check realm root contains only allowlisted domain directories
    for entry in "$realm_dir"/* "$realm_dir"/.*; do
        base="$(basename "$entry")"
        case "$base" in
            .|..|'*'|'.*') continue ;;
        esac
        if [ ! -e "$entry" ]; then
            continue
        fi
        if [ ! -d "$entry" ]; then
            echo "FAIL: Stray file at $realm_name/$base (only allowlisted domain directories are permitted)" >&2
            FAILED=1
            continue
        fi
        if ! in_list "$base" "$allowed_domains"; then
            echo "FAIL: Unregistered directory $realm_name/$base/ (add to allowlist in scripts/check-canons.sh or move canons to an existing domain)" >&2
            FAILED=1
        fi
    done

    # 2. Verify every allowlisted domain exists under realm and contains at least one .canon.md canon
    for dir in $allowed_domains; do
        if [ ! -d "$realm_dir/$dir" ]; then
            echo "FAIL: Allowlisted directory $realm_name/$dir/ is missing" >&2
            FAILED=1
            continue
        fi
        canon_count="$(find "$realm_dir/$dir" -maxdepth 1 -type f -name '*.canon.md' | wc -l | tr -d ' ')"
        if [ "$canon_count" -eq 0 ]; then
            echo "FAIL: Directory $realm_name/$dir/ contains no .canon.md canon files" >&2
            FAILED=1
        fi
    done

    # 3. Verify no nested subdirectories and only *.canon.md (or optional README.md) under <realm>/<domain>/, and validate tags
    for dir_path in "$realm_dir"/*; do
        if [ ! -d "$dir_path" ]; then
            continue
        fi
        dir="$(basename "$dir_path")"
        for entry in "$dir_path"/* "$dir_path"/.*; do
            base="$(basename "$entry")"
            case "$base" in
                .|..|'*'|'.*') continue ;;
            esac
            if [ ! -e "$entry" ]; then
                continue
            fi
            if [ -d "$entry" ]; then
                echo "FAIL: Nested subdirectory $realm_name/$dir/$base/ is forbidden (embedded corpus must be flat one level beneath $realm_name/)" >&2
                FAILED=1
                continue
            fi
            case "$base" in
                *.canon.md) ;;
                README.md) continue ;;
                *)
                    echo "FAIL: Non-canon file $realm_name/$dir/$base is forbidden under $realm_name/ (expected *.canon.md or README.md)" >&2
                    FAILED=1
                    continue
                    ;;
            esac

            CHECKED=$((CHECKED + 1))
            rel="$realm_name/$dir/$base"
            tags="$(extract_tags "$entry")"

            if [ -z "$tags" ]; then
                echo "FAIL: $rel declares no tags in frontmatter" >&2
                FAILED=1
                continue
            fi

            has_domain=0
            has_internal=0
            for tag in $tags; do
                if ! in_list "$tag" "$ALLOWED_TAGS"; then
                    echo "FAIL: $rel uses unregistered tag '$tag'" >&2
                    FAILED=1
                fi
                if [ "$tag" = "$dir" ]; then
                    has_domain=1
                fi
                if [ "$tag" = "internal" ]; then
                    has_internal=1
                fi
            done

            if [ "$has_internal" -ne 0 ]; then
                echo "FAIL: $rel carries 'internal' tag inside $realm_name/ (move repo-local canons to .canons/)" >&2
                FAILED=1
            fi
            if [ "$has_domain" -eq 0 ]; then
                echo "FAIL: $rel resides in $realm_name/$dir/ but is missing the '$dir' tag" >&2
                FAILED=1
            fi
        done
    done
}

check_embedded_realm "$STANDARD_DIR" "canons/standard" "$ALLOWED_STANDARD_DOMAINS"
check_embedded_realm "$EXTENDED_DIR" "canons/extended" "$ALLOWED_EXTENDED_DOMAINS"

# 4. Verify .canons/ is flat (repo-local dogfood canons + optional README.md/policy-chains.yaml/file-types.yaml) and every canon carries 'internal'
local_canon_count=0
for entry in "$LOCAL_CANONS_DIR"/* "$LOCAL_CANONS_DIR"/.*; do
    base="$(basename "$entry")"
    case "$base" in
        .|..|'*'|'.*') continue ;;
    esac
    if [ ! -e "$entry" ]; then
        continue
    fi
    if [ -d "$entry" ]; then
        echo "FAIL: Subdirectory .canons/$base/ is forbidden (repo-local canons must reside flat under .canons/, exportable domains under canons/standard/ or canons/extended/)" >&2
        FAILED=1
        continue
    fi
    case "$base" in
        *.canon.md) ;;
        README.md|policy-chains.yaml|file-types.yaml) continue ;;
        *)
            echo "FAIL: Non-canon file .canons/$base is forbidden under .canons/ (expected *.canon.md, README.md, policy-chains.yaml, or file-types.yaml)" >&2
            FAILED=1
            continue
            ;;
    esac

    local_canon_count=$((local_canon_count + 1))
    CHECKED=$((CHECKED + 1))
    rel=".canons/$base"
    tags="$(extract_tags "$entry")"

    if [ -z "$tags" ]; then
        echo "FAIL: $rel declares no tags in frontmatter" >&2
        FAILED=1
        continue
    fi

    has_internal=0
    for tag in $tags; do
        if ! in_list "$tag" "$ALLOWED_TAGS"; then
            echo "FAIL: $rel uses unregistered tag '$tag'" >&2
            FAILED=1
        fi
        if [ "$tag" = "internal" ]; then
            has_internal=1
        fi
    done

    if [ "$has_internal" -eq 0 ]; then
        echo "FAIL: $rel resides in .canons/ but is missing the 'internal' tag" >&2
        FAILED=1
    fi
done

if [ "$local_canon_count" -eq 0 ]; then
    echo "FAIL: Directory .canons/ contains no .canon.md canon files" >&2
    FAILED=1
fi

# 5. Verify README.md corpus table domain-set parity against canons/standard/ and canons/extended/
if [ ! -f "$README_FILE" ]; then
    echo "FAIL: README.md not found at $README_FILE" >&2
    FAILED=1
else
    readme_standard_dirs="$(awk '
        /^## The Canon Corpus/ { in_section = 1; next }
        in_section && /^## / { exit }
        in_section && /^\|/ {
            line = $0
            while (match(line, /\(canons\/standard\/[a-z0-9-]+\/\)/)) {
                tok = substr(line, RSTART + 17, RLENGTH - 19)
                print tok
                line = substr(line, RSTART + RLENGTH)
            }
        }
    ' "$README_FILE" | sort -u)"

    readme_extended_dirs="$(awk '
        /^## The Canon Corpus/ { in_section = 1; next }
        in_section && /^## / { exit }
        in_section && /^\|/ {
            line = $0
            while (match(line, /\(canons\/extended\/[a-z0-9-]+\/\)/)) {
                tok = substr(line, RSTART + 17, RLENGTH - 19)
                print tok
                line = substr(line, RSTART + RLENGTH)
            }
        }
    ' "$README_FILE" | sort -u)"

    for dir in $ALLOWED_STANDARD_DOMAINS; do
        if ! in_list "$dir" "$readme_standard_dirs"; then
            echo "FAIL: README.md corpus table is missing domain 'canons/standard/$dir/'" >&2
            FAILED=1
        fi
    done

    for rdir in $readme_standard_dirs; do
        if ! in_list "$rdir" "$ALLOWED_STANDARD_DOMAINS"; then
            echo "FAIL: README.md corpus table lists unregistered domain 'canons/standard/$rdir/'" >&2
            FAILED=1
        fi
    done

    for dir in $ALLOWED_EXTENDED_DOMAINS; do
        if ! in_list "$dir" "$readme_extended_dirs"; then
            echo "FAIL: README.md corpus table is missing domain 'canons/extended/$dir/'" >&2
            FAILED=1
        fi
    done

    for rdir in $readme_extended_dirs; do
        if ! in_list "$rdir" "$ALLOWED_EXTENDED_DOMAINS"; then
            echo "FAIL: README.md corpus table lists unregistered domain 'canons/extended/$rdir/'" >&2
            FAILED=1
        fi
    done
fi

if [ "$FAILED" -ne 0 ]; then
    echo "" >&2
    echo "Canon corpus taxonomy check failed." >&2
    exit 1
fi

echo "Canon corpus taxonomy check passed: $CHECKED canon(s) across $(printf '%s\n' "$ALLOWED_STANDARD_DOMAINS" | grep -c '[^[:space:]]') standard domain(s), $(printf '%s\n' "$ALLOWED_EXTENDED_DOMAINS" | grep -c '[^[:space:]]') extended domain(s), and .canons/."
exit 0
