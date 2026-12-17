#!/bin/sh
set -eu

# Helper script to execute a 4-step teardown of a completed/merged worktree:
# 1. Removes the worktree directory (git worktree remove)
# 2. Force-deletes the local branch (git branch -D)
# 3. Deletes the remote branch on origin if present (git push origin --delete)
# 4. Prunes stale worktree metadata (git worktree prune)

export NO_COLOR=1
export TERM=dumb

MAX_BYTES=8192
FORCE=false
OFFLINE=false
TARGET=""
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
Usage: $0 [-f|--force] [--offline] [branch-or-worktree]

Executes the 4-step teardown of a completed/merged feature worktree.

Teardown Options:
  -f, --force   Force removal of the worktree even if it has local modifications

Network Options:
  --offline     Skip remote branch check and deletion on 'origin'

General Options:
  -h, --help    Show this help message and exit

Examples:
  $0 18-github-pr
  $0 --force 18-github-pr
  $0 --offline 18-github-pr
EOF
}

PARSING_FLAGS=true
while [ "$#" -gt 0 ]; do
  if [ "$PARSING_FLAGS" = true ]; then
    case "$1" in
      -f|--force)
        FORCE=true
        shift
        continue
        ;;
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

  if [ -z "$TARGET" ]; then
    TARGET="$1"
  else
    echo "Error: Unexpected additional argument '$1'. Run '$0 [-f|--force] [--offline] <branch-or-worktree>' or '$0 --help'." >&2
    exit 2
  fi
  shift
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
    SHUNTED_LOG="/tmp/worktree-finish-${STEP_NAME}-$(date +%s).log"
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
  ACTIVE_TMP="$(mktemp "/tmp/worktree-finish-${STEP_NAME}.XXXXXX")"
  set +e
  "$@" > "$ACTIVE_TMP" 2>&1
  RC=$?
  set -e
  flush_shunted_stderr "$ACTIVE_TMP" "$STEP_NAME"
  return "$RC"
}

COMMON_DIR="$(git rev-parse --git-common-dir 2>/dev/null || true)"
if [ -z "$COMMON_DIR" ]; then
  echo "Error: Not inside a Git repository. Run 'cd <path-to-git-worktree>' and re-run '$0'." >&2
  exit 1
fi

COMMON_DIR_ABS="$(cd "$COMMON_DIR" && pwd -P)"
CONTAINER_ROOT="$(dirname "$COMMON_DIR_ABS")"

# If no target specified, check current branch
if [ -z "$TARGET" ]; then
  CURRENT_BRANCH="$(git branch --show-current 2>/dev/null || true)"
  if [ -n "$CURRENT_BRANCH" ] && [ "$CURRENT_BRANCH" != "main" ] && [ "$CURRENT_BRANCH" != "master" ]; then
    TARGET="$CURRENT_BRANCH"
  else
    echo "Error: Missing required <branch-or-worktree>. Run 'git worktree list' to inspect worktrees, then run '$0 <branch-or-worktree>'." >&2
    exit 2
  fi
fi

# Strip potential trailing slashes
TARGET="${TARGET%/}"

BRANCH=""
WORKTREE_PATH=""

# Check if TARGET is an issue number (e.g. '13')
case "$TARGET" in
  ''|*[!0-9]*)
    ;;
  *)
    MATCHED_BRANCH="$(git for-each-ref --format='%(refname:short)' refs/heads/ | grep "^${TARGET}-" | head -n 1 || true)"
    if [ -n "$MATCHED_BRANCH" ]; then
      BRANCH="$MATCHED_BRANCH"
    fi
    ;;
esac

if [ -z "$BRANCH" ]; then
  if git rev-parse --verify --quiet "refs/heads/${TARGET}" >/dev/null 2>&1; then
    BRANCH="$TARGET"
  else
    BASE="$(basename "$TARGET")"
    if git rev-parse --verify --quiet "refs/heads/${BASE}" >/dev/null 2>&1; then
      BRANCH="$BASE"
    fi
  fi
fi

# Protect primary branches
if [ "$BRANCH" = "main" ] || [ "$BRANCH" = "master" ] || [ "$TARGET" = "main" ] || [ "$TARGET" = "master" ]; then
  echo "Error: Refusing to finish or delete protected branch '${TARGET}'. Run 'git worktree list' and pass a feature branch or worktree to '$0 <branch-or-worktree>'." >&2
  exit 1
fi

# Find worktree path for this branch
if [ -n "$BRANCH" ]; then
  WORKTREE_PATH="$(git worktree list --porcelain | awk -v b="refs/heads/${BRANCH}" '
    /^worktree / { wt = substr($0, 10) }
    $1 == "branch" && $2 == b { print wt }
  ')"
fi

# If worktree path not found by branch, check if TARGET itself is a valid directory
if [ -z "$WORKTREE_PATH" ]; then
  if [ -d "$TARGET" ]; then
    WORKTREE_PATH="$(cd "$TARGET" && pwd -P)"
  elif [ -d "${CONTAINER_ROOT}/${TARGET}" ]; then
    WORKTREE_PATH="${CONTAINER_ROOT}/${TARGET}"
  fi
fi

# If BRANCH is still unknown but WORKTREE_PATH is known, determine branch from worktree list
if [ -z "$BRANCH" ] && [ -n "$WORKTREE_PATH" ]; then
  BRANCH="$(git worktree list --porcelain | awk -v p="${WORKTREE_PATH}" '
    $1 == "worktree" && $2 == p { match_wt = 1 }
    match_wt && $1 == "branch" { sub("refs/heads/", "", $2); print $2; exit }
    /^$/ { match_wt = 0 }
  ')"
fi

CURRENT_PWD="$(pwd -P)"
# If currently inside the worktree being deleted, fail fast to avoid orphaned cwd
if [ -n "$WORKTREE_PATH" ]; then
  case "$CURRENT_PWD" in
    "$WORKTREE_PATH"|"$WORKTREE_PATH"/*)
      echo "Error: Cannot tear down worktree from inside its own directory. Run 'cd ../main && $0 ${TARGET}' instead." >&2
      exit 1
      ;;
  esac
fi

# 1. Remove worktree directory
if [ -n "$WORKTREE_PATH" ] && [ -d "$WORKTREE_PATH" ]; then
  if [ "$FORCE" = true ]; then
    run_shunted_stderr worktree-remove git -C "$CONTAINER_ROOT" worktree remove --force "$WORKTREE_PATH"
  else
    if ! run_shunted_stderr worktree-remove git -C "$CONTAINER_ROOT" worktree remove "$WORKTREE_PATH"; then
      echo "Error: Failed to remove worktree '${WORKTREE_PATH}'. Commit/stash changes or re-run '$0 --force ${TARGET}'." >&2
      exit 1
    fi
  fi
fi

# 2. Force delete local branch
if [ -n "$BRANCH" ] && git rev-parse --verify --quiet "refs/heads/${BRANCH}" >/dev/null 2>&1; then
  run_shunted_stderr branch-delete git -C "$CONTAINER_ROOT" branch -D "$BRANCH"
fi

# 3. Delete remote branch on origin if it exists (fail non-zero on remote error unless --offline)
if [ -n "$BRANCH" ] && git remote | grep -q '^origin$'; then
  if [ "$OFFLINE" = true ]; then
    echo "Warning: Running in --offline mode; skipping remote branch deletion on 'origin' for '${BRANCH}'." >&2
  else
    ACTIVE_TMP="$(mktemp /tmp/worktree-finish-ls-remote.XXXXXX)"
    echo_cmd git ls-remote --heads origin "$BRANCH"
    set +e
    git ls-remote --heads origin "$BRANCH" > "$ACTIVE_TMP" 2>&1
    LS_RC=$?
    set -e
    if [ "$LS_RC" -ne 0 ]; then
      flush_shunted_stderr "$ACTIVE_TMP" ls-remote
      echo "Error: Failed to query remote branch '${BRANCH}' on 'origin'. Check network/SSH access and run 'git push origin --delete ${BRANCH}', or re-run '$0 --offline ${TARGET}' to skip remote deletion." >&2
      exit "$LS_RC"
    fi
    REMOTE_PRESENT=false
    if grep -Fq "refs/heads/${BRANCH}" "$ACTIVE_TMP"; then
      REMOTE_PRESENT=true
    fi
    rm -f "$ACTIVE_TMP"
    ACTIVE_TMP=""
    if [ "$REMOTE_PRESENT" = true ]; then
      if ! run_shunted_stderr push-delete git push origin --delete "$BRANCH"; then
        echo "Error: Failed to delete remote branch '${BRANCH}' on 'origin'. Check network/SSH access and run 'git push origin --delete ${BRANCH}'." >&2
        exit 1
      fi
    fi
  fi
fi

# 4. Prune worktrees
run_shunted_stderr prune git -C "$CONTAINER_ROOT" worktree prune

if [ -n "$BRANCH" ]; then
  echo "removed-branch: ${BRANCH}"
fi
if [ -n "$WORKTREE_PATH" ]; then
  echo "removed-worktree: ${WORKTREE_PATH}"
fi
