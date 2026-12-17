#!/bin/sh
set -eu

# Helper script to safely synchronize the 'main' branch in a triangular Git layout.
# Updates local main and pushes to origin/main without switching branch in current worktree.

export NO_COLOR=1
export TERM=dumb

MAX_BYTES=8192
OFFLINE=false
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
Usage: $0 [--offline]

Safely fast-forwards the local 'main' worktree from upstream/main and pushes to origin/main.

Network Options:
  --offline    Skip git fetch and git push; fast-forward from cached remote refs

General Options:
  -h, --help   Show this help message and exit

Examples:
  $0
  $0 --offline
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --offline)
      OFFLINE=true
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Error: Unknown argument '$1'. Run '$0 --help' for valid options." >&2
      exit 2
      ;;
  esac
done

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
    SHUNTED_LOG="/tmp/worktree-sync-${STEP_NAME}-$(date +%s).log"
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
  ACTIVE_TMP="$(mktemp "/tmp/worktree-sync-${STEP_NAME}.XXXXXX")"
  set +e
  "$@" > "$ACTIVE_TMP" 2>&1
  RC=$?
  set -e
  flush_shunted_stderr "$ACTIVE_TMP" "$STEP_NAME"
  return "$RC"
}

# Determine common git dir and container root
COMMON_DIR="$(git rev-parse --git-common-dir 2>/dev/null || true)"
if [ -z "$COMMON_DIR" ]; then
  echo "Error: Not inside a Git repository. Run 'cd <path-to-git-worktree>' and re-run '$0'." >&2
  exit 1
fi

COMMON_DIR_ABS="$(cd "$COMMON_DIR" && pwd -P)"
CONTAINER_ROOT="$(dirname "$COMMON_DIR_ABS")"

# Locate main worktree
MAIN_WORKTREE="$(git worktree list --porcelain | awk '
  /^worktree / { wt = substr($0, 10) }
  /^branch refs\/heads\/main$/ { print wt }
')"

if [ -z "$MAIN_WORKTREE" ] || [ ! -d "$MAIN_WORKTREE" ]; then
  if [ -d "${CONTAINER_ROOT}/main" ]; then
    MAIN_WORKTREE="${CONTAINER_ROOT}/main"
  else
    echo "Error: Could not locate 'main' worktree checkout. Run 'git -C \"${CONTAINER_ROOT}\" worktree add main main' and re-run '$0'." >&2
    exit 1
  fi
fi

# Ensure main worktree is clean (shunted to avoid unbounded output in shell variables)
ACTIVE_TMP="$(mktemp /tmp/worktree-sync-status.XXXXXX)"
echo_cmd git -C "$MAIN_WORKTREE" status --porcelain
git -C "$MAIN_WORKTREE" status --porcelain > "$ACTIVE_TMP" 2>&1
if [ -s "$ACTIVE_TMP" ]; then
  echo "Error: 'main' worktree has uncommitted modifications. Run 'git -C \"${MAIN_WORKTREE}\" stash' (or commit them) before re-running '$0'." >&2
  flush_shunted_stderr "$ACTIVE_TMP" status
  exit 1
fi
rm -f "$ACTIVE_TMP"
ACTIVE_TMP=""

# Determine upstream remote (prefer upstream, fallback to origin)
REMOTE_UPSTREAM="upstream"
if ! git remote | grep -q '^upstream$'; then
  REMOTE_UPSTREAM="origin"
fi

# Determine origin remote for pushing
REMOTE_ORIGIN="origin"
HAS_ORIGIN=false
if git remote | grep -q '^origin$'; then
  HAS_ORIGIN=true
fi

# Fetch upstream (fail non-zero unless --offline is explicitly requested)
if [ "$OFFLINE" = true ]; then
  if ! git rev-parse --verify --quiet "${REMOTE_UPSTREAM}/main" >/dev/null 2>&1; then
    echo "Error: Cached ref '${REMOTE_UPSTREAM}/main' does not exist locally. Reconnect and run 'git fetch ${REMOTE_UPSTREAM} main' (or re-run '$0' without '--offline')." >&2
    exit 1
  fi
  echo "Warning: Running in --offline mode; skipping git fetch and git push, syncing from cached ${REMOTE_UPSTREAM}/main." >&2
else
  if ! run_shunted_stderr fetch git fetch "$REMOTE_UPSTREAM" --prune; then
    echo "Error: Failed to fetch from '${REMOTE_UPSTREAM}'. Check network/SSH access and run 'git fetch ${REMOTE_UPSTREAM} --prune', or re-run '$0 --offline' to sync from cached refs." >&2
    exit 1
  fi
fi

# Fast-forward main
if ! run_shunted_stderr merge git -C "$MAIN_WORKTREE" merge --ff-only "${REMOTE_UPSTREAM}/main"; then
  echo "Error: Fast-forward merge of '${REMOTE_UPSTREAM}/main' into '${MAIN_WORKTREE}' failed. Inspect with 'git -C \"${MAIN_WORKTREE}\" status' and reconcile local commits before re-running '$0'." >&2
  exit 1
fi

# Push to origin/main if online and origin differs from upstream
if [ "$OFFLINE" = false ] && [ "$HAS_ORIGIN" = true ] && [ "$REMOTE_ORIGIN" != "$REMOTE_UPSTREAM" ]; then
  if ! run_shunted_stderr push git -C "$MAIN_WORKTREE" push "$REMOTE_ORIGIN" main; then
    echo "Error: Failed to push 'main' to '${REMOTE_ORIGIN}'. Check network/SSH access and run 'git -C \"${MAIN_WORKTREE}\" push ${REMOTE_ORIGIN} main', or re-run '$0 --offline' to sync locally only." >&2
    exit 1
  fi
fi

echo "worktree: ${MAIN_WORKTREE}"
echo "synced-with: ${REMOTE_UPSTREAM}/main"
if [ "$OFFLINE" = true ]; then
  echo "mode: offline"
else
  echo "mode: online"
fi
