---
name: pr-preflight
description: >-
  Runs Canon Clerk's shift-left pre-flight verification gauntlet before pushing
  or opening a pull request: validates PR titles against pr-title-lint.yml,
  executes offline CI parity checks (license, file size, canon taxonomy, fmt,
  clippy, tests, validate), runs conditional workflow/metadata checks, and runs
  live canon-clerk vet (default) or opt-in canon-clerk audit with PR metadata
  forwarded. Invoke when prompted to: "Run pre-flight checks", "Verify before
  PR", "Check PR title", "Audit my WIP changes", or "Ready to open PR?".
---

# PR Pre-Flight Skill

Executes the local shift-left verification pipeline inside an active feature worktree prior to pushing or opening a pull request.

---

## Companion Script

The composite runner resides in `.agents/skills/pr-preflight/scripts/preflight.sh` and must be executed from inside a worktree checkout (not the workspace super-root).

### `preflight.sh [options] [-- <extra vet/audit args>]`

Executes in fail-fast order:
1. Validates `--pr-title` (when provided) via `./scripts/check-pr-title.sh` against `.github/workflows/pr-title-lint.yml`.
2. Runs `./scripts/check.sh` (license headers, file-size bounds, canon taxonomy, `cargo fmt --check`, `cargo clippy`, `cargo test`, `validate --all-canons --max-warnings 0`).
3. Runs conditional checks when matching paths appear in the diff (`python3 .github/scripts/repo_settings.py check` for `.github/settings.json`; `zizmor` for `.github/workflows/*.yml`, failing closed if `zizmor` is missing unless `--allow-missing-zizmor` / `CANON_CLERK_ALLOW_MISSING_ZIZMOR=1` is set).
4. Runs live **`canon-clerk vet --sort score-asc --diff -`** (default, ~3–5s) against the `upstream/main` merge-base with `--pr-title`, `--pr-body` / `--pr-body-file`, and branch commit messages (`<merge-base>..HEAD` via repeated `--commit-message` when commits exist ahead of the merge-base, unless `--commit-message` or `--commit-messages-file` is passed after `--`) forwarded, streaming `vet`'s native stylish provenance funnel and contested shortlist ordered lowest-score first (scores, exception scores, and localized spans) for immediate agent self-adjudication (override ordering via `-- --sort <order>`). Pass `--audit` to opt into full **`canon-clerk audit --sort score-asc --diff -`** + interactive HTML report at `/tmp/pr-preflight-report-<timestamp>.html` (or a custom destination via `--report-out <path>`) via `canon-clerk report` on both pass and fail verdicts.

```bash
# Default pre-flight (PR title lint + offline checks + fast live `canon-clerk vet` with PR metadata):
./.agents/skills/pr-preflight/scripts/preflight.sh \
  --pr-title "feat(cli): add output format flag (#123)" \
  --pr-body-file /tmp/pr-body.md

# Opt into full local `canon-clerk audit` + interactive HTML report
# (optionally pass `--report-out <path>` to write directly to an artifact path):
./.agents/skills/pr-preflight/scripts/preflight.sh \
  --pr-title "feat(cli): add output format flag (#123)" \
  --pr-body-file /tmp/pr-body.md \
  --audit \
  --report-out /path/to/audit-report.html

# Forward extra arguments directly to `canon-clerk vet` (or `audit` with `--audit`):
./.agents/skills/pr-preflight/scripts/preflight.sh \
  --pr-title "feat(cli): add output format flag (#123)" \
  --pr-body-file /tmp/pr-body.md \
  -- --provider google

# Inner-loop deterministic checks only (NOT a substitute for pre-PR live vet):
./.agents/skills/pr-preflight/scripts/preflight.sh \
  --pr-title "feat(cli): add output format flag (#123)" \
  --no-live

# Live vet only (ONLY after offline checks have already passed on this commit,
# e.g. retrying unsandboxed after a sandboxed `--no-live` run; add `--audit` for full audit):
./.agents/skills/pr-preflight/scripts/preflight.sh \
  --pr-title "feat(cli): add output format flag (#123)" \
  --pr-body-file /tmp/pr-body.md \
  --no-checks
```

### Standalone PR Title Check

To validate a candidate PR title alone before calling `gh pr create` or `gh pr edit`:

```bash
./scripts/check-pr-title.sh "feat(spec,canons): introduce Precedent directive (#420)"
```

---

## Operational Invariants

1. **Run Both Phases (Offline Checks + Live Vet) Before Pushing or Opening a PR:** Always ensure both offline checks (`--checks`, default) and live vetting (`--vet` / `--live`, default) run on the current commit before pushing or creating a pull request so semantic canon violations are caught locally rather than in CI. Reserve `--no-live` (or `--no-vet`; `--no-audit` is a deprecated alias) for fast inner-loop iteration or sandboxed offline verification, and reserve `--no-checks` strictly for running the live phase after offline checks have already passed on the exact same commit (for example, retrying unsandboxed after a sandboxed `--no-live` run). Whenever substantive code or documentation edits are made *after* an earlier pre-flight pass, treat the prior live `vet` as stale and re-run live `vet` (and targeted `audit` where needed) rather than relying solely on `--no-live` offline checks before pushing.
2. **Self-Adjudicate Contested `vet` Shortlists (Exit Code `1`):** When `preflight.sh` exits `0`, offline checks passed and `0` cases were contested. When offline checks pass and `canon-clerk vet` flags contested cases, `preflight.sh` propagates exit `1` and streams `vet`'s contested shortlist (each canon's direct/exception scores and localized spans):
   - **Inspect** each contested canon against its localized spans (or modified exhibits).
   - **Fix real violations** and re-run `preflight.sh` (including live `vet`, not just `--no-live`, so edits are checked for regressions across all canons).
   - **Escalate low-scoring or borderline cases to targeted `audit` before pushing:** For any contested `vet` item scoring below `0.50` (where the discriminator leans non-compliant)—or any low-scoring item you are inclined to dismiss as a false positive—do not self-adjudicate purely by eye. Run a targeted local `audit` with PR metadata forwarded first:
     ```bash
     ./.agents/skills/pr-preflight/scripts/preflight.sh \
       --no-checks --audit \
       --pr-title "<title>" \
       --pr-body-file <path> \
       -- --canon <path|glob>
     ```
     (Repeat `--canon <path|glob>` to check multiple contested canons in one pass, or omit `-- --canon ...` to run a full `preflight.sh --no-checks --audit`.)
   - **Benign false positives:** Only dismiss a contested item without fixing it after confirming compliance (including targeted `audit` for items below `0.50` or any borderline dismissal); you do not need to force `vet` to exit `0`—CI enforces full `canon-clerk audit` as the authoritative gate on every PR.
3. **Stage or Commit New Files First:** `preflight.sh` diffs tracked files against the `upstream/main` merge-base (`git diff <merge-base>`). Stage new files with `git add` (or commit them) before running `preflight.sh` so they are included in the diff.
4. **Draft PR Body to a File and Forward Both `--pr-title` and `--pr-body-file` Before Opening a PR:** Draft the candidate PR body to a file (for example `/tmp/pr-body.md`) first, pass both `--pr-title` and `--pr-body-file` to `preflight.sh` so PR-title and PR-body canons evaluate locally (omitting `--pr-body` / `--pr-body-file` emits a warning and skips PR-body canons), and reuse that exact `--body-file` when calling `gh pr create`.
5. **Inspect Shunted Logs on Failure:** Output exceeding 8KB is automatically shunted to `/tmp/pr-preflight-<step>-<timestamp>.log`; passing intermediate steps (`check`, `zizmor`) emit a short 5-line raw tail plus the shunted path to preserve stdout budget for the final `vet`/`audit` output, while failures and live output include a 60-line raw tail plus the full log path. Inspect the full file rather than re-running individual commands blindly.
6. **Surface Interactive HTML Audit Reports as Artifacts (`--audit` mode):** When `--audit` is used, `preflight.sh` writes a self-contained HTML report to `/tmp/pr-preflight-report-<timestamp>.html` by default (or to `--report-out <path>`, creating parent directories as needed) and prints its path for user inspection. If the host harness supports rendered HTML artifact storage/previews, pass `--report-out <artifact-path>` directly to `preflight.sh --audit` so the generated HTML is written verbatim in one step (preserving its inline-script CSP hash) as a user-facing artifact rather than copying from `/tmp` or merely linking a `/tmp` file (which opens raw HTML source in most IDEs); otherwise, share the default `/tmp` path directly.
7. **PR Body Hygiene:** Before running `gh pr create`, ensure the PR body omits CI checklists and file-by-file diff narration.
