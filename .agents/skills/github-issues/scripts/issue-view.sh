#!/bin/sh
set -eu

# Helper script to inspect a specific issue in Canon Clerk.
# Adheres to agent-scripts and shell-scripts canons:
# - POSIX Bourne Shell
# - External command echoing to stderr via echo_cmd
# - Unadorned plain text output
# - Output shunting when output exceeds 8KB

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

run_view() {
  if ! command -v gh >/dev/null 2>&1; then
    echo "Error: GitHub CLI ('gh') is required but not installed." >&2
    exit 1
  fi

  ISSUE_NUMBER=""
  INCLUDE_COMMENTS=false
  FORMAT="default"
  REPO=""

  while [ "$#" -gt 0 ]; do
    case "$1" in
      -c|--comments)
        INCLUDE_COMMENTS=true
        shift
        ;;
      --json)
        FORMAT="json"
        shift
        ;;
      -R|--repo)
        if [ "$#" -lt 2 ]; then
          echo "Error: Option '$1' requires a repository argument (<owner/repo>)." >&2
          exit 1
        fi
        REPO="$2"
        shift 2
        ;;
      -h|--help)
        echo "Usage: $0 <issue-number> [options]"
        echo "Options:"
        echo "  -c, --comments            Include issue comments"
        echo "  --json                    Output raw JSON (entire payload)"
        echo "  -R, --repo <owner/repo>   Override repository target"
        echo "  -h, --help                Show this help message"
        exit 0
        ;;
      -*)
        echo "Error: Unknown option '$1'." >&2
        echo "Run '$0 --help' for usage." >&2
        exit 1
        ;;
      *)
        if [ -z "$ISSUE_NUMBER" ]; then
          ISSUE_NUMBER="${1#\#}"
        else
          echo "Error: Unexpected argument '$1'." >&2
          exit 1
        fi
        shift
        ;;
    esac
  done

  if [ -z "$ISSUE_NUMBER" ]; then
    echo "Error: Issue number is required." >&2
    echo "Usage: $0 <issue-number> [options]" >&2
    exit 1
  fi

  case "$ISSUE_NUMBER" in
    ''|*[!0-9]*)
      echo "Error: Issue number must be digits only (got: '$ISSUE_NUMBER')." >&2
      exit 1
      ;;
  esac

  # 1. Resolve repository
  if [ -z "$REPO" ]; then
    REPO_URL=""
    if UPSTREAM_URL="$(git config --get remote.upstream.url 2>/dev/null)"; then
      REPO_URL="$UPSTREAM_URL"
    elif ORIGIN_URL="$(git config --get remote.origin.url 2>/dev/null)"; then
      REPO_URL="$ORIGIN_URL"
    fi

    if [ -n "$REPO_URL" ]; then
      REPO="$(printf '%s\n' "$REPO_URL" | sed -E 's#(git@github\.com:|https://github\.com/)([^/]+/[^/.]+)(\.git)?$#\2#')"
    fi
    if [ -z "$REPO" ]; then
      REPO="PAIR-code/canon-clerk"
    fi
  fi

  # 2. Output
  FIELDS="number,title,state,author,labels,milestone,assignees,createdAt,updatedAt,url,closedByPullRequestsReferences,body"
  if [ "$INCLUDE_COMMENTS" = true ]; then
    FIELDS="${FIELDS},comments"
  fi

  if [ "$FORMAT" = "json" ]; then
    echo_cmd gh issue view "$ISSUE_NUMBER" --repo "$REPO" --json "$FIELDS"
    gh issue view "$ISSUE_NUMBER" --repo "$REPO" --json "$FIELDS"
  elif [ "$INCLUDE_COMMENTS" = true ]; then
    echo_cmd gh issue view "$ISSUE_NUMBER" --repo "$REPO" --json "$FIELDS" --jq '...'
    gh issue view "$ISSUE_NUMBER" --repo "$REPO" --json "$FIELDS" --jq '
      del(.body, .comments),
      "---",
      .body,
      (if (.comments | length) > 0 then
        "\n--- comments ---",
        (.comments[] | "\n[" + .author.login + " @ " + .createdAt + "]\n" + .body)
      else empty end)
    '
  else
    echo_cmd gh issue view "$ISSUE_NUMBER" --repo "$REPO" --json "$FIELDS" --jq '...'
    gh issue view "$ISSUE_NUMBER" --repo "$REPO" --json "$FIELDS" --jq '
      del(.body),
      "---",
      .body
    '
  fi
}

# Output shunting when exceeding 8KB per canon
TMP_OUT="$(mktemp /tmp/issue-view-out.XXXXXX)"
set +e
( set -eu; run_view "$@" ) > "$TMP_OUT"
EXIT_CODE=$?
set -e

SIZE="$(wc -c < "$TMP_OUT" | tr -d ' ')"
MAX_BYTES=8192

# Extract issue number for filename if present in args
TARGET_ID="view"
for arg in "$@"; do
  case "$arg" in
    [0-9]*|\#[0-9]*)
      TARGET_ID="${arg#\#}"
      break
      ;;
  esac
done

if [ "$SIZE" -gt "$MAX_BYTES" ]; then
  SHUNTED_FILE="/tmp/issue-${TARGET_ID}-$(date +%s).md"
  mv "$TMP_OUT" "$SHUNTED_FILE"
  TMP_OUT=""
  head -n 50 "$SHUNTED_FILE"
  echo "" >&2
  echo "[OUTPUT TRUNCATED: Issue content (${SIZE} bytes) exceeds 8KB limit]" >&2
  echo "Complete issue content written to: ${SHUNTED_FILE}" >&2
else
  cat "$TMP_OUT"
  rm -f "$TMP_OUT"
  TMP_OUT=""
fi

exit "$EXIT_CODE"
