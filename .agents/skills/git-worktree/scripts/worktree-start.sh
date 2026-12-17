#!/bin/sh
set -eu

# Helper script to scaffold a new feature worktree in a triangular Git layout.

export NO_COLOR=1
export TERM=dumb

MAX_BYTES=8192
OFFLINE=false
ISSUE=""
SLUG=""
POS_COUNT=0
POS_1=""
POS_2=""
ACTIVE_TMP=""

# Invoked indirectly via trap handlers below.
# shellcheck disable=SC2329
cleanup_tmp() {
  if [ -n "$ACTIVE_TMP" ]; then
    rm -f "$ACTIVE_TMP"
  fi
}
trap cleanup_tmp EXIT
trap 'cleanup_tmp; exit 130' INT
trap 'cleanup_tmp; exit 143' TERM

usage() {
  cat <<EOF
Usage: $0 [--offline] <issue-number> <slug>
       $0 [--offline] <issue-number>-<slug>

Scaffolds a new isolated feature worktree branched off upstream/main.

Network Options:
  --offline    Skip git fetch and branch from cached <remote>/main

General Options:
  -h, --help   Show this help message and exit

Examples:
  $0 42 my-feature
  $0 42-my-feature
  $0 --offline 42 my-feature
EOF
}

PARSING_FLAGS=true
while [ "$#" -gt 0 ]; do
  if [ "$PARSING_FLAGS" = true ]; then
    case "$1" in
      --offline)
        OFFLINE=true
        shift
        continue
        ;;
      -h|--help)
        usage
        exit 0
        ;;
      --)
        PARSING_FLAGS=false
        shift
        continue
        ;;
      -*)
        echo "Error: Unknown option '$1'. Run '$0 --help' for valid options." >&2
        exit 2
        ;;
    esac
  fi

  POS_COUNT=$((POS_COUNT + 1))
  if [ "$POS_COUNT" -eq 1 ]; then
    POS_1="$1"
  elif [ "$POS_COUNT" -eq 2 ]; then
    POS_2="$1"
  else
    echo "Error: Too many arguments ('$1'). Run '$0 42 my-feature' or '$0 --help' for usage." >&2
    exit 2
  fi
  shift
done

if [ "$POS_COUNT" -eq 2 ]; then
  ISSUE="$POS_1"
  SLUG="$POS_2"
elif [ "$POS_COUNT" -eq 1 ]; then
  case "$POS_1" in
    *-*)
      ISSUE="${POS_1%%-*}"
      SLUG="${POS_1#*-}"
      ;;
    *)
      echo "Error: Single argument must use '<issue-number>-<slug>' format (got: '$POS_1'). Run '$0 42 my-feature' or '$0 42-my-feature'." >&2
      exit 2
      ;;
  esac
else
  echo "Error: Missing required <issue-number> and <slug>. Run '$0 42 my-feature' or '$0 --help' for usage." >&2
  exit 2
fi

# Validate issue number (digits only)
case "$ISSUE" in
  ''|*[!0-9]*)
    echo "Error: Issue number must contain only digits (got: '$ISSUE'). Example: '$0 42 my-feature'." >&2
    exit 2
    ;;
esac

# Validate slug (lowercase alphanumeric and hyphens)
case "$SLUG" in
  ''|*[!a-z0-9-]*)
    echo "Error: Slug must contain only lowercase letters, digits, and hyphens (got: '$SLUG'). Example: '$0 ${ISSUE} my-feature-slug'." >&2
    exit 2
    ;;
esac

echo_cmd() {
  printf '+' >&2
  for arg in "$@"; do
    printf ' %s' "$arg" >&2
  done
  printf '\n' >&2
}

flush_shunted_stderr() {
  LOG_PATH="$1"
  STEP_NAME="$2"
  SIZE="$(wc -c < "$LOG_PATH" | tr -d ' ')"
  if [ "$SIZE" -gt "$MAX_BYTES" ]; then
    SHUNTED_LOG="/tmp/worktree-start-${STEP_NAME}-$(date +%s).log"
    mv "$LOG_PATH" "$SHUNTED_LOG"
    ACTIVE_TMP=""
    tail -n 60 "$SHUNTED_LOG" >&2
    echo "[OUTPUT TRUNCATED: ${STEP_NAME} output (${SIZE} bytes) exceeds 8KB limit]" >&2
    echo "Complete ${STEP_NAME} log written to: ${SHUNTED_LOG}" >&2
  else
    if [ "$SIZE" -gt 0 ]; then
      cat "$LOG_PATH" >&2
    fi
    rm -f "$LOG_PATH"
    ACTIVE_TMP=""
  fi
}

run_shunted_stderr() {
  STEP_NAME="$1"
  shift
  echo_cmd "$@"
  ACTIVE_TMP="$(mktemp "/tmp/worktree-start-${STEP_NAME}.XXXXXX")"
  set +e
  "$@" > "$ACTIVE_TMP" 2>&1
  RC=$?
  set -e
  flush_shunted_stderr "$ACTIVE_TMP" "$STEP_NAME"
  return "$RC"
}

BRANCH="${ISSUE}-${SLUG}"

# Determine common git dir and container root
COMMON_DIR="$(git rev-parse --git-common-dir 2>/dev/null || true)"
if [ -z "$COMMON_DIR" ]; then
  echo "Error: Not inside a Git repository. Run 'cd <path-to-git-worktree>' and re-run '$0 ${ISSUE} ${SLUG}'." >&2
  exit 1
fi

COMMON_DIR_ABS="$(cd "$COMMON_DIR" && pwd -P)"
CONTAINER_ROOT="$(dirname "$COMMON_DIR_ABS")"

TARGET_DIR="${CONTAINER_ROOT}/${BRANCH}"

if [ -d "$TARGET_DIR" ]; then
  echo "Error: Worktree directory '${TARGET_DIR}' already exists. Run 'cd \"${TARGET_DIR}\"' to reuse it, or './.agents/skills/git-worktree/scripts/worktree-finish.sh \"${BRANCH}\"' to remove it." >&2
  exit 1
fi

if git rev-parse --verify --quiet "refs/heads/${BRANCH}" >/dev/null 2>&1; then
  echo "Error: Local branch '${BRANCH}' already exists. Run 'git -C \"${CONTAINER_ROOT}\" worktree add \"${BRANCH}\" \"${BRANCH}\"' to check it out, or 'git branch -D \"${BRANCH}\"' to recreate it." >&2
  exit 1
fi

# Determine upstream remote (prefer upstream, fall back to origin)
REMOTE="upstream"
if ! git remote | grep -q '^upstream$'; then
  REMOTE="origin"
fi

# Fetch latest refs from remote (fail non-zero unless --offline is explicitly requested)
if [ "$OFFLINE" = true ]; then
  if ! git rev-parse --verify --quiet "${REMOTE}/main" >/dev/null 2>&1; then
    echo "Error: Cached ref '${REMOTE}/main' does not exist locally. Reconnect and run 'git fetch ${REMOTE} main' (or re-run '$0 ${ISSUE} ${SLUG}' without '--offline')." >&2
    exit 1
  fi
  echo "Warning: Running in --offline mode; skipping git fetch and branching from cached ${REMOTE}/main." >&2
else
  if ! run_shunted_stderr fetch git fetch "$REMOTE" --prune; then
    echo "Error: Failed to fetch from '${REMOTE}'. Check network/SSH access and run 'git fetch ${REMOTE} --prune', or re-run '$0 --offline ${ISSUE} ${SLUG}' to branch from cached '${REMOTE}/main'." >&2
    exit 1
  fi
fi

# Create the worktree and branch
run_shunted_stderr worktree-add git -C "$CONTAINER_ROOT" worktree add -b "$BRANCH" "$BRANCH" "${REMOTE}/main"

echo "branch: ${BRANCH}"
echo "directory: ${TARGET_DIR}"
echo "next: cd ${TARGET_DIR}"
