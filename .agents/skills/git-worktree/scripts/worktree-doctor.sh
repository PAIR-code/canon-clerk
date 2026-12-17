#!/bin/sh
set -eu

# Helper script to audit active worktrees, check status, and identify merged PRs.

export NO_COLOR=1
export TERM=dumb

MAX_BYTES=8192
OFFLINE=false
TMP_OUT=""
TMP_WT=""

# Invoked indirectly via trap handlers below.
# shellcheck disable=SC2329
cleanup_tmp() {
  if [ -n "$TMP_OUT" ]; then
    rm -f "$TMP_OUT"
  fi
  if [ -n "$TMP_WT" ]; then
    rm -f "$TMP_WT"
  fi
}
trap cleanup_tmp EXIT
trap 'cleanup_tmp; exit 130' INT
trap 'cleanup_tmp; exit 143' TERM

usage() {
  cat <<EOF
Usage: $0 [--offline]

Audits active worktrees, stale prune candidates, per-worktree status, and merged GitHub PRs.

Options:
  --offline    Skip GitHub merged PR query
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
      echo "Error: Unknown option '$1'. Run '$0 --help' for valid options." >&2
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

# Verify inside a Git repository
COMMON_DIR="$(git rev-parse --git-common-dir 2>/dev/null || true)"
if [ -z "$COMMON_DIR" ]; then
  echo "Error: Not inside a Git repository. Run 'cd <path-to-git-worktree>' and re-run '$0'." >&2
  exit 1
fi

resolve_repo() {
  R="$(git config --get remote.upstream.url 2>/dev/null | sed -E 's#(git@github\.com:|https://github\.com/)([^/]+/[^/.]+)(\.git)?$#\2#' || true)"
  if [ -z "$R" ]; then
    R="$(git config --get remote.origin.url 2>/dev/null | sed -E 's#(git@github\.com:|https://github\.com/)([^/]+/[^/.]+)(\.git)?$#\2#' || true)"
  fi
  printf '%s' "$R"
}

run_audit() {
  # 1. Active worktrees and their tracking branches
  echo_cmd git worktree list -v
  git worktree list -v

  # 2. Check for dangling/stale worktrees
  echo_cmd git worktree prune --dry-run
  git worktree prune --dry-run

  # 3. Status of each active non-bare worktree
  TMP_WT="$(mktemp /tmp/worktree-doctor-list.XXXXXX)"
  echo_cmd git worktree list --porcelain
  git worktree list --porcelain > "$TMP_WT"
  awk '
    /^worktree / { wt = substr($0, 10); bare = 0 }
    /^bare$/ { bare = 1 }
    /^$/ { if (wt != "" && !bare) print wt; wt = ""; bare = 0 }
    END { if (wt != "" && !bare) print wt }
  ' "$TMP_WT" > "${TMP_WT}.paths"
  mv "${TMP_WT}.paths" "$TMP_WT"

  while IFS= read -r wt; do
    echo_cmd git -C "$wt" status --short
    git -C "$wt" status --short
  done < "$TMP_WT"
  rm -f "$TMP_WT"
  TMP_WT=""

  # 4. Merged pull requests (reapable worktrees)
  if [ "$OFFLINE" = true ]; then
    echo "Warning: Running in --offline mode; skipping GitHub merged PR query." >&2
    return 0
  fi

  REPO="$(resolve_repo)"
  if [ -n "$REPO" ] && command -v gh >/dev/null 2>&1; then
    echo_cmd gh pr list --repo "$REPO" --state merged --limit 20
    if ! gh pr list --repo "$REPO" --state merged --limit 20; then
      echo "Error: Failed to query merged pull requests from GitHub for '${REPO}'. Run 'gh auth login' or check network access, or re-run '$0 --offline' to audit local worktrees only." >&2
      return 1
    fi
  fi
}

# Capture stdout only (keeping command traces and errors on stderr) and shunt if >8KB
TMP_OUT="$(mktemp /tmp/worktree-doctor-out.XXXXXX)"
set +e
( set -eu; run_audit ) > "$TMP_OUT"
EXIT_CODE=$?
set -e

SIZE="$(wc -c < "$TMP_OUT" | tr -d ' ')"
if [ "$SIZE" -gt "$MAX_BYTES" ]; then
  SHUNTED_LOG="/tmp/worktree-doctor-$(date +%s).log"
  mv "$TMP_OUT" "$SHUNTED_LOG"
  TMP_OUT=""
  tail -n 60 "$SHUNTED_LOG"
  echo "[OUTPUT TRUNCATED: Output size (${SIZE} bytes) exceeds 8KB limit]" >&2
  echo "Complete audit report written to: ${SHUNTED_LOG}" >&2
else
  cat "$TMP_OUT"
  rm -f "$TMP_OUT"
  TMP_OUT=""
fi

exit "$EXIT_CODE"
