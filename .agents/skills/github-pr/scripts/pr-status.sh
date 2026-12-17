#!/bin/sh
set -eu

# Helper script to inspect pull request status and CI checks.
# Adheres to agent-scripts and shell-scripts canons:
# - POSIX Bourne Shell
# - External command echoing to stderr via echo_cmd
# - Unadorned plain text output
# - Output shunting when output exceeds 8KB

export NO_COLOR=1
export TERM=dumb
export GH_FORCE_TTY=false

TMP_OUT=""
# Invoked indirectly via trap handlers below.
# shellcheck disable=SC2329
cleanup_tmp() {
  if [ -n "$TMP_OUT" ]; then
    rm -f "$TMP_OUT"
  fi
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

run_status() {
  if ! command -v gh >/dev/null 2>&1; then
    echo "Error: GitHub CLI ('gh') is required but not installed." >&2
    exit 1
  fi

  # 1. Resolve repository
  REPO_URL=""
  if UPSTREAM_URL="$(git config --get remote.upstream.url 2>/dev/null)"; then
    REPO_URL="$UPSTREAM_URL"
  elif ORIGIN_URL="$(git config --get remote.origin.url 2>/dev/null)"; then
    REPO_URL="$ORIGIN_URL"
  fi

  REPO=""
  if [ -n "$REPO_URL" ]; then
    REPO="$(printf '%s\n' "$REPO_URL" | sed -E 's#(git@github\.com:|https://github\.com/)([^/]+/[^/.]+)(\.git)?$#\2#')"
  fi
  if [ -z "$REPO" ]; then
    REPO="PAIR-code/canon-clerk"
  fi

  # 2. Parse flags and PR number
  WATCH=false
  PR_NUMBER=""

  for arg in "$@"; do
    case "$arg" in
      -w|--watch)
        WATCH=true
        ;;
      *)
        PR_ARG="${arg#\#}"
        case "$PR_ARG" in
          ''|*[!0-9]*)
            echo "Error: Unexpected or invalid argument '$arg'." >&2
            echo "Usage: $0 [--watch] [pr-number]" >&2
            exit 1
            ;;
          *)
            if [ -n "$PR_NUMBER" ]; then
              echo "Error: Unexpected additional argument '$arg'." >&2
              echo "Usage: $0 [--watch] [pr-number]" >&2
              exit 1
            fi
            PR_NUMBER="$PR_ARG"
            ;;
        esac
        ;;
    esac
  done

  if [ -z "$PR_NUMBER" ]; then
    BRANCH=""
    if CURRENT_BRANCH="$(git branch --show-current 2>/dev/null)" && [ -n "$CURRENT_BRANCH" ]; then
      BRANCH="$CURRENT_BRANCH"
    elif HEAD_REF="$(git rev-parse --abbrev-ref HEAD 2>/dev/null)"; then
      BRANCH="$HEAD_REF"
    fi

    if [ -z "$BRANCH" ] || [ "$BRANCH" = "HEAD" ] || [ "$BRANCH" = "main" ] || [ "$BRANCH" = "master" ]; then
      echo "Error: Cannot auto-detect PR for branch '$BRANCH'. Please specify a PR number." >&2
      echo "Usage: $0 [--watch] [pr-number]" >&2
      exit 1
    fi

    echo_cmd gh pr list --repo "$REPO" --head "$BRANCH" --state open --json number --jq '.[0].number'
    PR_NUMBER="$(gh pr list --repo "$REPO" --head "$BRANCH" --state open --json number --jq '.[0].number')"
    if [ -z "$PR_NUMBER" ] || [ "$PR_NUMBER" = "null" ]; then
      echo_cmd gh pr list --repo "$REPO" --head "$BRANCH" --state all --limit 1 --json number --jq '.[0].number'
      PR_NUMBER="$(gh pr list --repo "$REPO" --head "$BRANCH" --state all --limit 1 --json number --jq '.[0].number')"
    fi

    if [ -z "$PR_NUMBER" ] || [ "$PR_NUMBER" = "null" ]; then
      echo "Error: No pull request found for branch '$BRANCH' in repository '$REPO'." >&2
      echo "Usage: $0 [--watch] [pr-number]" >&2
      exit 1
    fi
  fi

  # 3. Direct output of standard gh commands
  echo_cmd gh pr view "$PR_NUMBER" --repo "$REPO"
  gh pr view "$PR_NUMBER" --repo "$REPO"
  echo ""
  RC=0
  if [ "$WATCH" = true ]; then
    echo_cmd gh pr checks "$PR_NUMBER" --repo "$REPO" --watch
    if gh pr checks "$PR_NUMBER" --repo "$REPO" --watch; then
      RC=0
    else
      RC=$?
    fi
  else
    echo_cmd gh pr checks "$PR_NUMBER" --repo "$REPO"
    if gh pr checks "$PR_NUMBER" --repo "$REPO"; then
      RC=0
    else
      RC=$?
    fi
    if [ "$RC" -eq 8 ]; then
      echo "" >&2
      echo "Notice: Checks are still in progress." >&2
      echo "To watch until all checks complete, run:" >&2
      echo "  ./.agents/skills/github-pr/scripts/pr-status.sh --watch $PR_NUMBER" >&2
      RC=0
    fi
  fi
  return "$RC"
}

# Output shunting when exceeding 8KB per canon
TMP_OUT="$(mktemp /tmp/pr-status-out.XXXXXX)"
set +e
( set -eu; run_status "$@" ) > "$TMP_OUT"
EXIT_CODE=$?
set -e

# Strip terminal escape sequences and carriage returns before emitting
sed -i -e 's/\x1b\[[0-9;]*[a-zA-Z]//g' -e 's/\r//g' "$TMP_OUT"

SIZE="$(wc -c < "$TMP_OUT" | tr -d ' ')"
MAX_BYTES=8192

if [ "$SIZE" -gt "$MAX_BYTES" ]; then
  SHUNTED_LOG="/tmp/pr-status-$(date +%s).log"
  mv "$TMP_OUT" "$SHUNTED_LOG"
  TMP_OUT=""
  tail -n 60 "$SHUNTED_LOG"
  echo "" >&2
  echo "[OUTPUT TRUNCATED: Output size (${SIZE} bytes) exceeds 8KB limit]" >&2
  echo "Complete status report written to: ${SHUNTED_LOG}" >&2
else
  cat "$TMP_OUT"
  rm -f "$TMP_OUT"
  TMP_OUT=""
fi

exit "$EXIT_CODE"
