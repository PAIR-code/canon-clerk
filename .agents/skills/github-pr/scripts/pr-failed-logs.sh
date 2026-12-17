#!/bin/sh
set -eu

# Helper script to retrieve and inspect failing CI logs on GitHub pull requests.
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

run_failed_logs() {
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

  # 2. Direct inspection modes (--job <job-id> | --check-run <check-run-id>)
  if [ "${1:-}" = "--job" ]; then
    case "${2:-}" in
      ''|*[!0-9]*)
        echo "Error: --job requires a numeric job ID (got: '${2:-}')." >&2
        echo "Usage: $0 [pr-number]  OR  $0 --job <job-id>  OR  $0 --check-run <check-run-id>" >&2
        exit 1
        ;;
    esac
    dump_job_log "$REPO" "$2" "manual" "Direct Job Inspection"
    return $?
  fi

  if [ "${1:-}" = "--check-run" ]; then
    case "${2:-}" in
      ''|*[!0-9]*)
        echo "Error: --check-run requires a numeric check run ID (got: '${2:-}')." >&2
        echo "Usage: $0 [pr-number]  OR  $0 --job <job-id>  OR  $0 --check-run <check-run-id>" >&2
        exit 1
        ;;
    esac
    dump_check_run "$REPO" "$2"
    return $?
  fi

  # 3. Resolve PR number
  PR_NUMBER=""
  if [ "$#" -ge 1 ]; then
    PR_ARG="${1#\#}"
    case "$PR_ARG" in
      ''|*[!0-9]*)
        echo "Error: PR argument must be a valid PR number (got: '$1')." >&2
        echo "Usage: $0 [pr-number]  OR  $0 --job <job-id>  OR  $0 --check-run <check-run-id>" >&2
        exit 1
        ;;
      *)
        PR_NUMBER="$PR_ARG"
        ;;
    esac
  else
    BRANCH=""
    if CURRENT_BRANCH="$(git branch --show-current 2>/dev/null)" && [ -n "$CURRENT_BRANCH" ]; then
      BRANCH="$CURRENT_BRANCH"
    elif HEAD_REF="$(git rev-parse --abbrev-ref HEAD 2>/dev/null)"; then
      BRANCH="$HEAD_REF"
    fi

    if [ -z "$BRANCH" ] || [ "$BRANCH" = "HEAD" ] || [ "$BRANCH" = "main" ] || [ "$BRANCH" = "master" ]; then
      echo "Error: Cannot auto-detect PR for branch '$BRANCH'. Please specify a PR number." >&2
      echo "Usage: $0 [pr-number]  OR  $0 --job <job-id>  OR  $0 --check-run <check-run-id>" >&2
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
      echo "Usage: $0 [pr-number]  OR  $0 --job <job-id>  OR  $0 --check-run <check-run-id>" >&2
      exit 1
    fi
  fi

  # 4. Query failing checks using gh pr checks
  CHECKS_RC=0
  echo_cmd gh pr checks "$PR_NUMBER" --repo "$REPO" --json name,state,bucket,link --jq '.[] | select(.bucket == "fail") | [.name, .state, .link] | @tsv'
  FAILING_CHECKS="$(gh pr checks "$PR_NUMBER" --repo "$REPO" --json name,state,bucket,link --jq '.[] | select(.bucket == "fail") | [.name, .state, .link] | @tsv')" || CHECKS_RC=$?
  if [ "$CHECKS_RC" -ne 0 ]; then
    echo "Error: Failed to query checks for PR #${PR_NUMBER} in repository '${REPO}' (gh exit code ${CHECKS_RC}). Verify authentication with 'gh auth status' or confirm the PR exists with 'gh pr view ${PR_NUMBER} --repo ${REPO}'." >&2
    return "$CHECKS_RC"
  fi

  if [ -z "$FAILING_CHECKS" ]; then
    echo "No failing checks found for PR #${PR_NUMBER}."
    return 0
  fi

  echo "=== Failing Checks for PR #${PR_NUMBER} ==="
  echo "$FAILING_CHECKS"
  echo ""

  # 5. Retrieve and dump logs or check run details for each failing check
  printf '%s\n' "$FAILING_CHECKS" | {
    HAD_FAILURE=0
    while IFS="$(printf '\t')" read -r NAME STATE LINK; do
      JOB_ID="$(printf '%s\n' "$LINK" | sed -E -n 's#.*/actions/runs/[0-9]+/job/([0-9]+).*#\1#p')"
      if [ -n "$JOB_ID" ]; then
        if ! dump_job_log "$REPO" "$JOB_ID" "$PR_NUMBER" "$NAME"; then
          HAD_FAILURE=1
        fi
        continue
      fi

      CHECK_RUN_ID=""
      case "$LINK" in
        */actions/runs/*)
          ;;
        *)
          CHECK_RUN_ID="$(printf '%s\n' "$LINK" | sed -E -n 's#.*/runs/([0-9]+)([/?#].*|$)#\1#p')"
          ;;
      esac

      if [ -n "$CHECK_RUN_ID" ]; then
        if ! dump_check_run "$REPO" "$CHECK_RUN_ID"; then
          HAD_FAILURE=1
        fi
        continue
      fi

      echo "--- Check: ${NAME} (${STATE}) ---"
      echo "External check (no GitHub Actions job ID or Check Run ID): ${LINK}"
      echo ""
    done
    exit "$HAD_FAILURE"
  }
}

dump_check_run() {
  REPO="$1"
  CHECK_RUN_ID="$2"
  CHECK_RC=0

  echo_cmd gh api "repos/${REPO}/check-runs/${CHECK_RUN_ID}"
  if gh api "repos/${REPO}/check-runs/${CHECK_RUN_ID}"; then
    :
  else
    CHECK_RC=$?
    echo "Warning: Failed to fetch check run ${CHECK_RUN_ID} (exit code ${CHECK_RC}). Verify authentication with 'gh auth status' or inspect manually with 'gh api repos/${REPO}/check-runs/${CHECK_RUN_ID}'." >&2
    return "$CHECK_RC"
  fi
  echo ""

  echo_cmd gh api --paginate "repos/${REPO}/check-runs/${CHECK_RUN_ID}/annotations"
  if gh api --paginate "repos/${REPO}/check-runs/${CHECK_RUN_ID}/annotations"; then
    :
  else
    CHECK_RC=$?
    echo "Warning: Failed to fetch annotations for check run ${CHECK_RUN_ID} (exit code ${CHECK_RC}). Verify authentication with 'gh auth status' or inspect manually with 'gh api repos/${REPO}/check-runs/${CHECK_RUN_ID}/annotations'." >&2
    return "$CHECK_RC"
  fi
  echo ""
  return 0
}

dump_job_log() {
  REPO="$1"
  JOB_ID="$2"
  PR_NUMBER="$3"
  CHECK_NAME="$4"

  LOG_FILE="/tmp/pr-${PR_NUMBER}-job-${JOB_ID}.log"
  TMP_JOB_LOG="$(mktemp /tmp/pr-job-log.XXXXXX)"
  # Invoked indirectly via trap handlers below.
  # shellcheck disable=SC2329
  cleanup_job_log() {
    if [ -n "$TMP_JOB_LOG" ]; then
      rm -f "$TMP_JOB_LOG"
    fi
  }
  trap cleanup_job_log EXIT
  trap 'cleanup_job_log; exit 130' INT
  trap 'cleanup_job_log; exit 143' TERM

  echo "--- Job: ${CHECK_NAME} (ID: ${JOB_ID}) ---"
  echo_cmd gh api --allow-escape-sequences "repos/${REPO}/actions/jobs/${JOB_ID}/logs"
  if gh api --allow-escape-sequences "repos/${REPO}/actions/jobs/${JOB_ID}/logs" > "$TMP_JOB_LOG"; then
    :
  else
    RC=$?
    echo "Warning: Failed to fetch logs for job ID ${JOB_ID} via gh api (exit code ${RC})." >&2
    rm -f "$TMP_JOB_LOG"
    TMP_JOB_LOG=""
    return "$RC"
  fi

  # Strip terminal escapes from the saved log before promoting to persisted path
  sed -i -e 's/\x1b\[[0-9;]*[a-zA-Z]//g' -e 's/\r//g' "$TMP_JOB_LOG"
  mv "$TMP_JOB_LOG" "$LOG_FILE"
  TMP_JOB_LOG=""
  LOG_SIZE="$(wc -c < "$LOG_FILE" | tr -d ' ')"

  echo "Saved raw log to: ${LOG_FILE} (${LOG_SIZE} bytes)"
  echo ""

  MAX_BYTES=8192
  if [ "$LOG_SIZE" -gt "$MAX_BYTES" ]; then
    echo "=== Last 60 lines of log ==="
    tail -n 60 "$LOG_FILE"
    echo "=== End of tail ==="
    echo "View full log with: view_file ${LOG_FILE}"
  else
    echo "=== Complete Job Log ==="
    cat "$LOG_FILE"
    echo "=== End of log ==="
  fi
  echo ""
}

# Output shunting when exceeding 8KB per canon
TMP_OUT="$(mktemp /tmp/pr-failed-logs-out.XXXXXX)"
set +e
( set -eu; run_failed_logs "$@" ) > "$TMP_OUT"
EXIT_CODE=$?
set -e

SIZE="$(wc -c < "$TMP_OUT" | tr -d ' ')"
MAX_BYTES=8192

if [ "$SIZE" -gt "$MAX_BYTES" ]; then
  SHUNTED_LOG="/tmp/pr-failed-logs-$(date +%s).log"
  mv "$TMP_OUT" "$SHUNTED_LOG"
  TMP_OUT=""
  tail -n 60 "$SHUNTED_LOG" | tail -c "$MAX_BYTES"
  echo "" >&2
  echo "[OUTPUT TRUNCATED: Output size (${SIZE} bytes) exceeds 8KB limit]" >&2
  echo "Complete log written to: ${SHUNTED_LOG}" >&2
else
  cat "$TMP_OUT"
  rm -f "$TMP_OUT"
  TMP_OUT=""
fi

exit "$EXIT_CODE"
