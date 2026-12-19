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

# Composite shift-left pre-flight runner for Canon Clerk pull requests.

export NO_COLOR=1
export CARGO_TERM_COLOR=never
export CARGO_TERM_PROGRESS_WHEN=never
export TERM=dumb

if [ -d "$HOME/.cargo/bin" ]; then
  export PATH="$HOME/.cargo/bin:$PATH"
fi

# Match check.sh build accelerator flags so cargo run reuses the same fingerprint
if [ -z "${RUSTC_WRAPPER+set}" ] && command -v sccache >/dev/null 2>&1; then
  export RUSTC_WRAPPER=sccache
fi
if [ -z "${RUSTFLAGS+set}" ] && command -v mold >/dev/null 2>&1; then
  export RUSTFLAGS="-C link-arg=-fuse-ld=mold"
fi

ACTIVE_TMP=""
DIFF_FILE=""
CASELOAD_FILE=""
TELEMETRY_FILE=""
# Invoked indirectly via trap handlers below.
# shellcheck disable=SC2329
cleanup_tmp() {
  rm -f "$ACTIVE_TMP" "$DIFF_FILE" "$CASELOAD_FILE" "$TELEMETRY_FILE"
}
trap cleanup_tmp EXIT
trap 'cleanup_tmp; exit 130' INT
trap 'cleanup_tmp; exit 143' TERM

echo_cmd() {
  printf '+' >&2
  for arg in "$@"; do
    printf ' %s' "$arg" >&2
  done
  printf '\n' >&2
}

flush_shunted() {
  LOG_PATH="$1"
  STEP_NAME="$2"
  MODE="${3:-full}"
  SIZE="$(wc -c < "$LOG_PATH" | tr -d ' ')"
  if [ "$SIZE" -gt 8192 ]; then
    SHUNTED_LOG="/tmp/pr-preflight-${STEP_NAME}-$(date +%s).log"
    mv "$LOG_PATH" "$SHUNTED_LOG"
    ACTIVE_TMP=""
    if [ "$MODE" = "compact" ]; then
      TAIL_LINES=5
    else
      TAIL_LINES=60
    fi
    tail -n "$TAIL_LINES" "$SHUNTED_LOG"
    echo "" >&2
    echo "[OUTPUT TRUNCATED: ${STEP_NAME} output (${SIZE} bytes) exceeds 8KB limit]" >&2
    echo "Complete ${STEP_NAME} log written to: ${SHUNTED_LOG}" >&2
  else
    cat "$LOG_PATH"
    rm -f "$LOG_PATH"
    ACTIVE_TMP=""
  fi
}

print_help() {
  cat <<EOF
Usage: $0 [--pr-title <title>] [--pr-body <text> | --pr-body-file <path | ->] [--checks | --no-checks] [--vet | --live | --audit | --no-live | --no-vet] [--report-out <path>] [--allow-missing-zizmor] [-- <extra vet/audit args>]

Runs Canon Clerk shift-left pre-flight checks in fail-fast order: PR title
validation, offline CI parity checks, conditional metadata/workflow checks,
and live canon-clerk vet (default) or opt-in canon-clerk audit against the
upstream/main merge-base (automatically forwarding branch commit messages
in <merge-base>..HEAD unless --commit-message / --commit-messages-file is
passed after '--').

PR Metadata Options:
  --pr-title <title>          Validate PR title against pr-title-lint.yml and forward to vet/audit
  --pr-body <text>            Forward PR body text to canon-clerk vet/audit
  --pr-body-file <path | ->   Forward PR body file path (or '-' for stdin) to canon-clerk vet/audit

Execution Phase Options:
  --checks                    Run offline deterministic and conditional checks (default)
  --no-checks                 Skip offline deterministic and conditional checks (use only after checks passed on this commit)
  --vet, --live               Run live canon-clerk vet shortlist after deterministic checks (default)
  --audit                     Run full live canon-clerk audit + HTML report instead of vet
  --report-out <path>         Write the HTML audit report to <path> instead of /tmp/pr-preflight-report-<timestamp>.html (requires --audit)
  --no-live, --no-vet         Disable live canon-clerk phase (run deterministic checks only)
  --no-audit                  Deprecated alias for --no-live
  --allow-missing-zizmor      Warn instead of failing when zizmor is not installed and workflows changed
                              (fallback env: CANON_CLERK_ALLOW_MISSING_ZIZMOR=1)

General Options:
  -h, --help                  Show this help message and exit

Examples:
  ./.agents/skills/pr-preflight/scripts/preflight.sh --pr-title "feat(cli): add output flag (#123)"
  ./.agents/skills/pr-preflight/scripts/preflight.sh --pr-title "feat(cli): add output flag (#123)" --pr-body-file /tmp/pr-body.md
  ./.agents/skills/pr-preflight/scripts/preflight.sh --pr-title "feat(cli): add output flag (#123)" --audit
  ./.agents/skills/pr-preflight/scripts/preflight.sh --pr-title "feat(cli): add output flag (#123)" --audit --report-out /path/to/audit-report.html
  ./.agents/skills/pr-preflight/scripts/preflight.sh --pr-title "chore(agents): update preflight (#428)" --no-live
  ./.agents/skills/pr-preflight/scripts/preflight.sh --pr-title "chore(agents): update preflight (#428)" --no-checks
  ./.agents/skills/pr-preflight/scripts/preflight.sh --pr-title "feat(cli): add output flag (#123)" -- --provider google
EOF
}

REPO_ROOT="$(git rev-parse --show-toplevel 2>/dev/null || true)"
if [ -z "$REPO_ROOT" ] || [ ! -f "$REPO_ROOT/Cargo.toml" ]; then
  echo "Error: Must be executed from inside a Canon Clerk worktree checkout. Run 'cd <worktree>' (for example, 'cd main' or 'cd <issue>-<slug>') and retry." >&2
  exit 1
fi
cd "$REPO_ROOT"

PR_TITLE=""
PR_BODY=""
PR_BODY_FILE=""
REPORT_OUT=""
RUN_CHECKS=true
LIVE_MODE="vet"
EXPLICIT_VET=false
EXPLICIT_AUDIT=false
EXPLICIT_NO_LIVE=false
ALLOW_MISSING_ZIZMOR="${CANON_CLERK_ALLOW_MISSING_ZIZMOR:-0}"

while [ "$#" -gt 0 ]; do
  case "$1" in
    --pr-title)
      if [ "$#" -lt 2 ]; then
        echo "Error: --pr-title requires a value. Pass '--pr-title \"type(scope): subject\"' or run '$0 --help'." >&2
        exit 2
      fi
      PR_TITLE="$2"
      shift 2
      ;;
    --pr-body)
      if [ "$#" -lt 2 ]; then
        echo "Error: --pr-body requires a value. Pass '--pr-body \"<markdown>\"' or '--pr-body-file <path>', or run '$0 --help'." >&2
        exit 2
      fi
      PR_BODY="$2"
      shift 2
      ;;
    --pr-body-file)
      if [ "$#" -lt 2 ]; then
        echo "Error: --pr-body-file requires a value. Pass '--pr-body-file <path>' or '--pr-body-file -', or run '$0 --help'." >&2
        exit 2
      fi
      PR_BODY_FILE="$2"
      shift 2
      ;;
    --checks)
      RUN_CHECKS=true
      shift
      ;;
    --no-checks)
      RUN_CHECKS=false
      shift
      ;;
    --vet|--live)
      LIVE_MODE="vet"
      EXPLICIT_VET=true
      shift
      ;;
    --audit)
      LIVE_MODE="audit"
      EXPLICIT_AUDIT=true
      shift
      ;;
    --report-out)
      if [ "$#" -lt 2 ] || [ -z "$2" ]; then
        echo "Error: --report-out requires a non-empty file path. Pass '--audit --report-out <path>' or run '$0 --help'." >&2
        exit 2
      fi
      REPORT_OUT="$2"
      shift 2
      ;;
    --no-live|--no-vet)
      LIVE_MODE="none"
      EXPLICIT_NO_LIVE=true
      shift
      ;;
    --no-audit)
      echo "Note: --no-audit is deprecated; use --no-live (or --no-vet) to skip the live phase." >&2
      LIVE_MODE="none"
      EXPLICIT_NO_LIVE=true
      shift
      ;;
    --allow-missing-zizmor)
      ALLOW_MISSING_ZIZMOR=1
      shift
      ;;
    --)
      shift
      break
      ;;
    -h|--help)
      print_help
      exit 0
      ;;
    *)
      echo "Error: Unknown argument '$1'. Run '$0 --help' for valid options." >&2
      print_help >&2
      exit 2
      ;;
  esac
done

if [ "$EXPLICIT_VET" = true ] && [ "$EXPLICIT_AUDIT" = true ]; then
  echo "Error: --vet/--live and --audit are mutually exclusive. Omit both for default vet mode, or pass --audit for full local adjudication." >&2
  exit 2
fi

if [ "$EXPLICIT_NO_LIVE" = true ] && { [ "$EXPLICIT_VET" = true ] || [ "$EXPLICIT_AUDIT" = true ]; }; then
  echo "Error: --no-live/--no-vet/--no-audit cannot be combined with --vet/--live or --audit." >&2
  exit 2
fi

if [ "$RUN_CHECKS" = false ] && [ "$LIVE_MODE" = "none" ]; then
  echo "Error: --no-checks cannot be combined with --no-live/--no-vet/--no-audit because no pre-flight phase would run. Use --no-live for offline checks only, --no-checks for live vet only, --no-checks --audit for live audit only, or './scripts/check-pr-title.sh' for title validation alone." >&2
  exit 2
fi

if [ -n "$PR_BODY" ] && [ -n "$PR_BODY_FILE" ]; then
  echo "Error: --pr-body and --pr-body-file are mutually exclusive. Pass either '--pr-body \"<text>\"' or '--pr-body-file <path>', not both." >&2
  exit 2
fi

if [ -n "$REPORT_OUT" ]; then
  if [ "$LIVE_MODE" != "audit" ]; then
    echo "Error: --report-out requires --audit. Pass '--audit --report-out <path>' or omit --report-out." >&2
    exit 2
  fi
  case "$REPORT_OUT" in
    */)
      echo "Error: --report-out path '$REPORT_OUT' must be a file path, not a directory." >&2
      exit 2
      ;;
  esac
  if [ -d "$REPORT_OUT" ]; then
    echo "Error: --report-out path '$REPORT_OUT' is an existing directory; pass a file path." >&2
    exit 2
  fi
  for ARG in "$@"; do
    case "$ARG" in
      --output-caseload|--output-caseload=*)
        echo "Error: --report-out cannot be combined with '-- --output-caseload ...' because custom caseload capture skips automatic HTML report generation." >&2
        exit 2
        ;;
    esac
  done
  REPORT_OUT_DIR="$(dirname "$REPORT_OUT")"
  if ! mkdir -p "$REPORT_OUT_DIR"; then
    echo "Error: Failed to create parent directory '$REPORT_OUT_DIR' for --report-out '$REPORT_OUT'." >&2
    exit 1
  fi
fi

if [ "$PR_BODY_FILE" = "-" ]; then
  PR_BODY="$(cat)"
  PR_BODY_FILE=""
fi

# Verify daemon reachability up front so sandboxed runs fail immediately instead of stalling in cargo or tempting RUSTC_WRAPPER="" workarounds.
case "${RUSTC_WRAPPER:-}" in
  sccache|*/sccache)
    echo_cmd "$RUSTC_WRAPPER" --show-stats
    if ! SCCACHE_ERR="$("$RUSTC_WRAPPER" --show-stats 2>&1 >/dev/null)"; then
      echo "Error: sccache is enabled via RUSTC_WRAPPER='${RUSTC_WRAPPER}' for cross-worktree build caching, but its daemon is unreachable." >&2
      if [ -n "$SCCACHE_ERR" ]; then
        printf '%s\n' "$SCCACHE_ERR" >&2
      fi
      echo "Hint: This commonly happens inside a loopback/network-restricted sandbox." >&2
      echo "      Re-run './.agents/skills/pr-preflight/scripts/preflight.sh' outside the sandbox (or ensure the host sccache server is reachable)" >&2
      echo "      rather than clearing RUSTC_WRAPPER, so shared cross-worktree build caching is preserved." >&2
      exit 1
    fi
    ;;
esac

# 1. PR title validation (fail fast before building/testing)
if [ -n "$PR_TITLE" ]; then
  echo_cmd ./scripts/check-pr-title.sh "$PR_TITLE"
  ./scripts/check-pr-title.sh "$PR_TITLE"
fi

# 2. Deterministic offline CI parity checks (shunt >8KB output)
if [ "$RUN_CHECKS" = true ]; then
  ACTIVE_TMP="$(mktemp /tmp/pr-preflight-check.XXXXXX)"
  echo_cmd ./scripts/check.sh
  set +e
  ./scripts/check.sh > "$ACTIVE_TMP" 2>&1
  RC=$?
  set -e
  if [ "$RC" -eq 0 ]; then
    flush_shunted "$ACTIVE_TMP" check compact
  else
    flush_shunted "$ACTIVE_TMP" check full
    exit "$RC"
  fi
else
  echo "Offline checks skipped (--no-checks)." >&2
fi

# 3. Resolve merge-base for conditional checks and live canon audit
if [ -n "${CANON_CLERK_BASE_REF:-}" ]; then
  BASE_REF="$CANON_CLERK_BASE_REF"
elif git rev-parse --verify --quiet upstream/main >/dev/null 2>&1; then
  BASE_REF="upstream/main"
elif git rev-parse --verify --quiet origin/main >/dev/null 2>&1; then
  BASE_REF="origin/main"
elif git rev-parse --verify --quiet main >/dev/null 2>&1; then
  BASE_REF="main"
else
  echo "Error: Could not resolve base ref (tried upstream/main, origin/main, main). Set CANON_CLERK_BASE_REF explicitly." >&2
  exit 1
fi

BASE_COMMIT="$(git merge-base "$BASE_REF" HEAD)"

# 4. Conditional checks based on modified paths
if [ "$RUN_CHECKS" = true ]; then
  CHANGED_FILES="$(git diff --name-only "$BASE_COMMIT")"

  if printf '%s\n' "$CHANGED_FILES" | grep -Eq '^\.github/(settings\.json|scripts/repo_settings\.py|workflows/repo-metadata-check\.yml)$'; then
    echo_cmd python3 .github/scripts/repo_settings.py check
    python3 .github/scripts/repo_settings.py check
  fi

  WORKFLOW_FILES="$(printf '%s\n' "$CHANGED_FILES" | grep -E '^\.github/workflows/.*\.ya?ml$' || true)"
  if [ -n "$WORKFLOW_FILES" ]; then
    if command -v zizmor >/dev/null 2>&1; then
      ACTIVE_TMP="$(mktemp /tmp/pr-preflight-zizmor.XXXXXX)"
      # .github/workflows/*.yml paths are space-free and POSIX sh lacks arrays.
      # shellcheck disable=SC2086
      echo_cmd zizmor --no-progress $WORKFLOW_FILES
      set +e
      # shellcheck disable=SC2086
      zizmor --no-progress $WORKFLOW_FILES > "$ACTIVE_TMP" 2>&1
      RC=$?
      set -e
      if [ "$RC" -eq 0 ]; then
        flush_shunted "$ACTIVE_TMP" zizmor compact
      else
        flush_shunted "$ACTIVE_TMP" zizmor full
        exit "$RC"
      fi
    elif [ "$ALLOW_MISSING_ZIZMOR" = "1" ] || [ "$ALLOW_MISSING_ZIZMOR" = "true" ]; then
      echo "Warning: zizmor not found on PATH; skipping workflow security scan (--allow-missing-zizmor / CANON_CLERK_ALLOW_MISSING_ZIZMOR=1)." >&2
    else
      echo "Error: Workflow files changed, and zizmor is required for CI parity but was not found on PATH." >&2
      echo "  Install via 'cargo install --locked zizmor' or 'brew install zizmor'." >&2
      echo "  To opt out explicitly, pass '--allow-missing-zizmor' or set CANON_CLERK_ALLOW_MISSING_ZIZMOR=1." >&2
      exit 1
    fi
  fi
fi

# 5. Live semantic canon phase (vet by default, or opt-in audit; shunt >8KB output)
if [ "$LIVE_MODE" = "none" ]; then
  echo "Live canon-clerk phase disabled (--no-live)."
  exit 0
fi

DIFF_FILE="$(mktemp /tmp/pr-preflight-diff.XXXXXX)"
echo_cmd git diff "$BASE_COMMIT"
git diff "$BASE_COMMIT" > "$DIFF_FILE"

if [ ! -s "$DIFF_FILE" ]; then
  echo "No tracked changes found relative to $BASE_REF (merge-base $BASE_COMMIT). Skipping ${LIVE_MODE}."
  exit 0
fi

# Preserve any extra args passed after `--` while prepending PR metadata,
# branch commit messages, default score-asc sorting, and caseload/telemetry capture flags
HAS_OUTPUT_CASELOAD=false
HAS_LOG_FILE=false
HAS_SORT=false
HAS_COMMIT_MESSAGES=false
for ARG in "$@"; do
  case "$ARG" in
    --output-caseload|--output-caseload=*) HAS_OUTPUT_CASELOAD=true ;;
    --log-file|--log-file=*) HAS_LOG_FILE=true ;;
    --sort|--sort=*) HAS_SORT=true ;;
    --commit-message|--commit-message=*|--commit-messages-file|--commit-messages-file=*) HAS_COMMIT_MESSAGES=true ;;
  esac
done

set -- --diff - "$@"
if [ "$HAS_SORT" = false ]; then
  set -- --sort score-asc "$@"
fi
if [ "$HAS_COMMIT_MESSAGES" = false ]; then
  echo_cmd git rev-list "${BASE_COMMIT}..HEAD"
  BRANCH_COMMITS="$(git rev-list "${BASE_COMMIT}..HEAD")"
  WS_CHARS="$(printf ' \t\r\n')"
  # Iterate newest-first while prepending so flags arrive in chronological order.
  for COMMIT_SHA in $BRANCH_COMMITS; do
    echo_cmd git show -s --format=%B "$COMMIT_SHA"
    COMMIT_MSG="$(git show -s --format=%B "$COMMIT_SHA")"
    case "$COMMIT_MSG" in
      *[!"$WS_CHARS"]*)
        set -- --commit-message "$COMMIT_MSG" "$@"
        ;;
    esac
  done
fi
if [ "$LIVE_MODE" = "audit" ]; then
  if [ "$HAS_OUTPUT_CASELOAD" = false ]; then
    CASELOAD_FILE="$(mktemp /tmp/pr-preflight-caseload.XXXXXX)"
    set -- --output-caseload "$CASELOAD_FILE" "$@"
  fi
  if [ "$HAS_LOG_FILE" = false ]; then
    TELEMETRY_FILE="$(mktemp /tmp/pr-preflight-telemetry.XXXXXX)"
    set -- --log-file "$TELEMETRY_FILE" "$@"
  fi
fi
if [ -n "$PR_TITLE" ]; then
  set -- --pr-title "$PR_TITLE" "$@"
fi
if [ -n "$PR_BODY" ]; then
  set -- --pr-body "$PR_BODY" "$@"
elif [ -n "$PR_BODY_FILE" ]; then
  set -- --pr-body-file "$PR_BODY_FILE" "$@"
else
  echo "Warning: Neither --pr-body nor --pr-body-file was supplied; PR-body canons will be skipped locally. Draft the candidate PR body to a file and pass --pr-body-file <path> before opening a PR." >&2
fi

ACTIVE_TMP="$(mktemp "/tmp/pr-preflight-${LIVE_MODE}.XXXXXX")"
set +e
if [ -n "${CANON_CLERK_BIN:-}" ]; then
  echo_cmd "$CANON_CLERK_BIN" "$LIVE_MODE" "$@"
  "$CANON_CLERK_BIN" "$LIVE_MODE" "$@" < "$DIFF_FILE" > "$ACTIVE_TMP" 2>&1
  RC=$?
else
  echo_cmd cargo run --locked -- "$LIVE_MODE" "$@"
  cargo run --locked -- "$LIVE_MODE" "$@" < "$DIFF_FILE" > "$ACTIVE_TMP" 2>&1
  RC=$?
fi
set -e
flush_shunted "$ACTIVE_TMP" "$LIVE_MODE" full

if [ "$LIVE_MODE" = "audit" ] && [ -n "$CASELOAD_FILE" ] && [ -s "$CASELOAD_FILE" ]; then
  if [ -n "$REPORT_OUT" ]; then
    REPORT_HTML="$REPORT_OUT"
  else
    REPORT_HTML="/tmp/pr-preflight-report-$(date +%s).html"
  fi
  if [ -n "$TELEMETRY_FILE" ] && [ -s "$TELEMETRY_FILE" ]; then
    set -- "$CASELOAD_FILE" --telemetry "$TELEMETRY_FILE" -o "$REPORT_HTML"
  else
    set -- "$CASELOAD_FILE" -o "$REPORT_HTML"
  fi
  ACTIVE_TMP="$(mktemp /tmp/pr-preflight-report-log.XXXXXX)"
  set +e
  if [ -n "${CANON_CLERK_BIN:-}" ]; then
    echo_cmd "$CANON_CLERK_BIN" report "$@"
    "$CANON_CLERK_BIN" report "$@" > "$ACTIVE_TMP" 2>&1
    REPORT_RC=$?
  else
    echo_cmd cargo run --locked -- report "$@"
    cargo run --locked -- report "$@" > "$ACTIVE_TMP" 2>&1
    REPORT_RC=$?
  fi
  set -e
  flush_shunted "$ACTIVE_TMP" report full
  if [ "$REPORT_RC" -eq 0 ]; then
    echo "Interactive HTML audit report written to: ${REPORT_HTML}"
  else
    echo "Warning: canon-clerk report failed (exit ${REPORT_RC}); continuing with audit exit code ${RC}." >&2
  fi
fi

exit "$RC"
