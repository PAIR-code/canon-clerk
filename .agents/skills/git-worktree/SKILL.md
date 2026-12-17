---
name: git-worktree
description: >-
  Automates the lifecycle of triangular Git worktrees in Canon Clerk, including scaffolding
  new feature worktrees off upstream/main, safely synchronizing main without branch-lock errors,
  executing 4-step teardown post-merge, and auditing active worktrees. Invoke when prompted to:
  "Start working on issue #X", "Create a worktree", "Sync with upstream", "Sync main",
  "Clean up merged branch", "Teardown worktree", or "Audit worktrees".
---

# Git Worktree Skill

Automates management of Canon Clerk's triangular Git worktree lifecycle (`.bare` bare repository, container super-root, `main/` branch checkout, and isolated `<issue-number>-<slug>/` worktrees).

---

## Companion Scripts

All scripts reside in `.agents/skills/git-worktree/scripts/` (executable from any directory within the workspace). All scripts fail non-zero on remote/network errors by default; pass `--offline` to explicitly operate against cached local refs or skip remote checks, and `-h`/`--help` for usage examples.

### 1. `worktree-start.sh [--offline] <issue-number> <slug>`

Scaffolds a new feature worktree branched off `upstream/main` (fetches `upstream` by default; pass `--offline` to branch from cached `upstream/main`):

```bash
./.agents/skills/git-worktree/scripts/worktree-start.sh 18 github-pr
```

### 2. `worktree-sync.sh [--offline]`

Safely updates the local `main` worktree without branch collision errors (fetches `upstream` and pushes `origin/main` by default; pass `--offline` to fast-forward from cached `upstream/main` without remote I/O):

```bash
./.agents/skills/git-worktree/scripts/worktree-sync.sh
```

### 3. `worktree-finish.sh [-f|--force] [--offline] [target]`

Executes the complete 4-step teardown (removes worktree, deletes local branch, deletes remote tracking branch on `origin`, and prunes metadata; pass `--offline` to skip remote branch lookup/deletion):

```bash
# Target specific worktree / branch (from main):
./.agents/skills/git-worktree/scripts/worktree-finish.sh 18-github-pr
```

### 4. `worktree-doctor.sh [--offline]`

Transparently audits active worktrees, uncommitted modifications, and merged PRs eligible for cleanup (pass `--offline` to skip GitHub PR queries):

```bash
./.agents/skills/git-worktree/scripts/worktree-doctor.sh
```

---

## Operational Invariants

1. **Workspace Context Levels:**
   - **Super-root (Level A):** Contains `.bare/` and worktree directories. Only use for managing worktrees; never run builds, tests, or code edits here.
   - **Worktree checkout (Level B):** Active branch directory (`main/` or `<issue>-<slug>/`). Run all edits, tests, and commits here.
2. **Never Check Out `main` Directly:** Running `git checkout main` inside a feature worktree causes `fatal: 'main' is already checked out`. Use `worktree-sync.sh` instead.
3. **Safe Teardown Context:** When finishing a branch, always navigate to `main/` first (e.g. `cd ../main`) before invoking `worktree-finish.sh <branch-or-worktree>`. Attempting teardown from inside the target worktree will fail with an error to prevent an orphaned working directory.
4. **Explicit Offline Opt-In:** Remote failures (`git fetch`, `git push`, `git ls-remote`, `gh pr list`) always exit non-zero by default so network, SSH, or sandbox errors are never masked; pass `--offline` explicitly when working without remote connectivity.
