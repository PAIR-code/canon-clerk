---
name: issue-delivery
description: >-
  Orchestrates end-to-end GitHub issue delivery in Canon Clerk across four
  checkpointed phases—triage and alignment, worktree implementation and
  pre-flight verification, PR creation and CI watch, and post-merge teardown
  with an optional 3-bucket retrospective—by composing github-issues,
  git-worktree, doc-driven-change, pr-preflight, and github-pr. Invoke when
  prompted to: "Work on issue #X", "Deliver issue #X", "Implement issue #X
  end-to-end", "Take issue #X through PR", or "Run post-merge retro".
---

# Issue Delivery Orchestrator Skill

Coordinates Canon Clerk's atomic contribution skills into a four-phase delivery loop with explicit human-in-the-loop checkpoints.

---

## Phase 1: Triage & Align

1. Inspect the target issue and its comments using `github-issues`:
   ```bash
   ./.agents/skills/github-issues/scripts/issue-view.sh <number> --comments
   ```
2. Verify prerequisites and current repository state in `main/`, including any relevant canons under `.canons/` and `canons/`.
3. Surface ambiguities, scope conflicts, canon constraints, or open design decisions concisely.
4. **Checkpoint (Sign-Off):** Pause and wait for user approval before editing files or scaffolding a worktree, unless the user explicitly authorized proceeding autonomously.

---

## Phase 2: Implement → Commit → Pre-Flight Loop

1. **Lock Decisions (Optional):** If Phase 1 resolved scope or design changes, update the issue body first:
   ```bash
   gh issue edit <number> --repo PAIR-code/canon-clerk --body-file /tmp/issue-<number>-body.md
   ```
2. **Scaffold Worktree:** Create an isolated feature worktree using `git-worktree` and run all subsequent edits, builds, tests, and commits inside it:
   ```bash
   ./.agents/skills/git-worktree/scripts/worktree-start.sh <number> <slug>
   ```
3. **Implement:** Follow `doc-driven-change` when modifying system behavior or contracts (update `docs/architecture/` or `SPEC.md` first, then implement code and tests).
4. **Commit:** Create cohesive Conventional Commits (`feat`, `fix`, `refactor`, `test`, `docs`, `spec`, `chore`) with concise subjects.
5. **Draft Candidate PR Metadata:**
   - Choose a Conventional Commit PR title ending in `(#<number>)`.
   - Write the candidate PR body to a file (for example `/tmp/pr-body-<number>.md`), omitting CI checklists and file-by-file diff narration.
6. **Pre-Flight Loop:** Run `pr-preflight` with both `--pr-title` and `--pr-body-file`:
   ```bash
   ./.agents/skills/pr-preflight/scripts/preflight.sh \
     --pr-title "type(scope): subject (#<number>)" \
     --pr-body-file /tmp/pr-body-<number>.md
   ```
   - Self-adjudicate any contested `vet` shortlist per `pr-preflight` invariants: for any contested item scoring below `0.50` (or any low-scoring item you are inclined to dismiss as a false positive), run a targeted local `audit` (`preflight.sh --no-checks --audit --pr-title ... --pr-body-file ... -- --canon <path|glob>`) before pushing rather than dismissing purely by eye.
   - Fix real findings in follow-up commits and re-run `preflight.sh` with live `vet` (or targeted `audit` plus live `vet`) whenever substantive code or doc edits are made after an earlier pre-flight pass—do not stop at `--no-live` offline checks before pushing.
7. **Checkpoint (Push & PR Sign-Off):** Summarize the commits, pre-flight result, and candidate PR title/body, then pause for user sign-off before pushing or opening the PR.

---

## Phase 3: Push, Open PR & Watch CI

1. **Push Branch:** Push the feature branch to `origin`:
   ```bash
   git push -u origin <number>-<slug>
   ```
2. **Open PR:** Create the pull request reusing the exact vetted `--body-file`:
   ```bash
   gh pr create \
     --repo PAIR-code/canon-clerk \
     --base main \
     --title "type(scope): subject (#<number>)" \
     --body-file /tmp/pr-body-<number>.md
   ```
3. **Watch CI:** Monitor all status checks to completion using `github-pr`:
   ```bash
   ./.agents/skills/github-pr/scripts/pr-status.sh --watch
   ```
4. **Auto-Triage Failures:** If any check fails:
   - Retrieve logs and check-run annotations via `./.agents/skills/github-pr/scripts/pr-failed-logs.sh`.
   - Reproduce and fix locally (or update the PR title via `gh pr edit` for title-lint failures), re-run `pr-preflight`, push, and re-watch until all checks are green before handing back to the user.

---

## Phase 4: Post-Merge Teardown & Optional Retrospective

1. **Sync & Teardown:** After the PR is merged, navigate to `main/` and run `git-worktree` cleanup:
   ```bash
   cd ../main
   ./.agents/skills/git-worktree/scripts/worktree-sync.sh
   ./.agents/skills/git-worktree/scripts/worktree-finish.sh <number>-<slug>
   ```
2. **Optional 3-Bucket Retrospective:** Run when requested by the user or after notable session friction (CI failures, canon false positives/waffles, tooling snags, or uncovered schema gaps). Keep each bucket brief and evidence-backed:
   - **Canons (Signal vs. Noise):** Real catches vs. ambiguous or noisy rules → tighten canon wording or log an issue.
   - **Workflow & Tooling:** Local-vs-CI parity gaps or handoff friction → update skills/scripts or log an issue.
   - **Architecture & Schema Gaps:** Structural limitations surfaced mid-flight → log a scoped follow-up issue.

---

## Operational Invariants

1. **Delegate, Do Not Duplicate:** Invoke each atomic skill's companion scripts (`github-issues`, `git-worktree`, `doc-driven-change`, `pr-preflight`, `github-pr`) directly rather than re-implementing their workflows inline.
2. **Respect Checkpoints:** Never skip the Phase 1 (triage) or Phase 2 (push/PR) sign-off pauses unless the user explicitly authorizes autonomous progression.
3. **Preserve PR Body Parity:** Always pass the exact `--body-file` vetted by `preflight.sh` into `gh pr create`.
4. **Preserve Scope:** Log ancillary bugs, noisy canons, or schema gaps as follow-up issues instead of bundling drive-by edits into the active PR.
