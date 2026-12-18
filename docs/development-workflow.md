# Development Workflow

This guide covers day-to-day development practices for contributing to **Canon Clerk**, assuming you have completed the one-time machine setup in [Development Setup](development-setup.md).

Canon Clerk is designed for **AI-assisted pair programming**. As a contributor, you primarily steer project intent, review diffs, and guide architecture decisions, while your AI coding assistant (such as Antigravity, Claude Code, Cursor, or Copilot) executes the underlying operational workflows guided by [`AGENTS.md`](../AGENTS.md) and repository skills in [`.agents/skills/`](../.agents/skills/).

---

## 1. Picking Up Work

Before starting on code changes:

1. **Find or open an issue:** Check the [open issues](https://github.com/PAIR-code/canon-clerk/issues) on `PAIR-code/canon-clerk`. If you have a new idea or bug to report, open an issue first to discuss the design with maintainers.
2. **Claim the issue:** Leave a comment indicating you would like to work on it so effort isn't duplicated.

### Triaging & Inspecting Issues with Your AI Assistant

Your AI assistant can query and inspect issues directly using the `github-issues` skill:

#### Directing Your AI Assistant (Recommended)
Prompt your assistant:
> *"List open issues"* or *"Find issues related to worktrees"*  
> *"Inspect issue #41"* or *"Show me acceptance criteria for issue #18"*

**What happens:** Your assistant activates the `github-issues` skill, querying the canonical repository without remote ambiguity, streaming unadorned TSV tables, and safely shunting large issue bodies.

#### Under the Hood & Manual Fallback
Under the hood, the assistant runs the companion scripts:
```bash
# List open issues in an unadorned TSV table:
./.agents/skills/github-issues/scripts/issue-list.sh [options] [query]

# Inspect a specific issue's metadata, markdown body, and acceptance criteria:
./.agents/skills/github-issues/scripts/issue-view.sh <issue-number>
```

---

## 2. Feature Worktrees & Branch Lifecycle

Canon Clerk uses Git worktrees in a triangular layout (`.bare`, super-root container, `main/`, and isolated feature worktrees) to keep workspaces clean and isolate development tasks.

### Branch & Worktree Naming Convention

All branches and worktree directories follow the convention:

```text
<issue-number>-<slug>
```

**Examples:**
- `1-development-setup`
- `4-conventional-commits`
- `13-git-worktree-skill`

---

### Starting a New Task

#### Directing Your AI Assistant (Recommended)
Prompt your assistant:
> *"Start working on issue #18"* or *"Scaffold a worktree for issue #18 github-pr"*

**What happens:** Your assistant consults [`AGENTS.md`](../AGENTS.md), activates the `git-worktree` skill, runs the scaffolding helper (which creates the branch and sets up the worktree), and sets its working directory context to the newly created worktree.

#### Under the Hood & Manual Fallback
Under the hood, the assistant runs the companion script:
```bash
./.agents/skills/git-worktree/scripts/worktree-start.sh <issue-number> <slug>
```

If you are working without an AI assistant, you can run the script above directly, or execute the raw commands from your workspace container super-root:
```bash
git fetch upstream --prune
git worktree add -b <issue-number>-<slug> <issue-number>-<slug> upstream/main
cd <issue-number>-<slug>
```

---

### Syncing with Upstream

Because `main` is checked out in its own dedicated worktree directory, running `git checkout main` from inside a feature worktree will fail with a Git branch-lock collision error.

#### Directing Your AI Assistant (Recommended)
Prompt your assistant:
> *"Sync main with upstream"* or *"Update local main before I rebase"*

**What happens:** The assistant invokes `worktree-sync.sh`, safely updating `<container>/main` via `git -C` and pushing to your personal fork (`origin/main`) without switching branches or altering your current worktree.

#### Under the Hood & Manual Fallback
Under the hood, the assistant runs:
```bash
./.agents/skills/git-worktree/scripts/worktree-sync.sh
```

Or perform the operations manually from anywhere:
```bash
git fetch upstream --prune
git -C main merge --ff-only upstream/main
git -C main push origin main
```


---

## 3. Making Changes & Committing

### Conventional Commits

Canon Clerk strictly enforces the [Conventional Commits](https://www.conventionalcommits.org/) specification for all commit messages and PR titles.

To maintain clarity across a growing monorepo while supporting **Spec-Driven Development (SDD)**, our convention follows a strict orthogonal matrix:
* **The Scope is ALWAYS the Surface / Component:** `(core)`, `(schema)`, `(configuration)`, `(cli)`, `(action)`, `(canons)`, `(agents)`, `(spec)`, `(deps)`, `(deps-dev)`, `(readme)`.
* **The Type is ALWAYS the Intent:** `spec`, `feat`, `fix`, `test`, `docs`, `chore`, `build`, `ci`, `refactor`, `perf`, `revert`.

```text
type(scope): description
```

**Common Examples:**
- `feat(cli): add list subcommand` (user-facing functionality)
- `chore(canons): add canons governing cli design` (internal repository rule)
- `chore(agents): update worktree lifecycle skill` (internal assistant tooling)
- `docs: add development workflow guide` (documentation)
- `ci: add PR title linting workflow` (CI automation)

> [!TIP]
> **Complete Reference Specification:**
> For the complete surface-to-prefix mapping, SemVer release rules, GitHub label taxonomy, and Spec-Driven Development (SDD) progression, see the **[Conventional Commit & Label Taxonomy Reference](conventional-commits.md)**.

### Iterative Branch Commits

Feel free to make granular, WIP, or exploratory commits on your feature branch while developing and addressing review feedback. Because all PRs are squash-merged upon completion, your branch commit history will be squashed into a single clean commit on `main`.

### Scope Discipline: Shunt vs. Upstream Chase

To preserve atomic commits, full historical provenance, and clean squash-merge changelogs, pull requests must strictly adhere to their motivating issue mandate (enforced via [`canons/standard/git-workflow/pr-changes-must-be-sanctioned.canon.md`](../canons/standard/git-workflow/pr-changes-must-be-sanctioned.canon.md)).

When you or your AI assistant encounter an unrelated bug, missing configuration, or cleanup opportunity mid-task, avoid folding the drive-by fix into the in-flight PR. Instead, employ one of two disciplined escape hatches:

1. **Shunt it (Recommended):** Immediately file a new tracking issue documenting the problem, discovery context, and proposed fix. Keep your current branch and PR strictly focused on its original mandate.
2. **Upstream Chase (Deliberate Expansion):** If the out-of-band change is genuinely coupled or strictly necessary for the current task to land, deliberately expand the mandate by updating the motivating Issue text and PR description *before* committing the change.

### Doc-Driven Architecture (DDA)

Canon Clerk employs **Doc-Driven Architecture (DDA)** to specify architectural contracts, DAG schemas, CLI flags, exit codes, and engine behaviors before writing code.

The living system architecture resides directly under [`docs/architecture/`](architecture/overview.md) (with formal canon syntax in [`SPEC.md`](../SPEC.md)). Rather than relying on external SDD tooling or separate specification silos, the documentation itself serves as the authoritative, executable design standard.

#### The DDA Progression

1. **Spec First (Design Phase):**
   - Author or edit the relevant architectural documents under `docs/architecture/` (e.g. `overview.md`, `nodes/<stage>.md`, `scheduling.md`).
   - Define conceptual caseload deltas, data plane invariants, stage-prefixed CLI flags, localized Mermaid dataflows, and exit code contracts.
   - Commit using `spec(<surface>):` or `docs(architecture):`.
2. **Diff Analysis & Planning:**
   - Inspect the git diff against `upstream/main` to identify all contract shifts across models, flags, and domain logic.
   - Draft an implementation tasklist organized into progressive milestones (domain models, adapters, tests, integration).
3. **Verify / TDD & Implement:**
   - Author unit, DAG scheduling, and conformance tests matching the documented specification.
   - Write code fulfilling the architectural contract using `feat(<surface>):` or `fix(<surface>):`.
4. **Baseline & Push:**
   - Verify that all tests pass, exit codes adhere to the documented contract, and code matches the docs 1:1.

#### Directing Your AI Assistant (Recommended)

Prompt your assistant:
> *"Plan implementation based on the architecture diff"*  
> *"Draft a tasklist matching the updated configure node spec"*  
> *"Implement tasks from the doc-driven plan"*  

**What happens:** The assistant activates the `doc-driven-change` skill in `.agents/skills/doc-driven-change/` to inspect the documentation diff against `upstream/main`, structure a progressive task breakdown, and implement the change against the documented contracts.

### Shift-Left Pre-Flight Verification

Before pushing a branch or opening a pull request, run the `pr-preflight` skill to execute the local shift-left gauntlet (PR title linting, offline CI parity checks, conditional metadata/workflow checks, and live `canon-clerk vet`—or opt-in `--audit` for full local adjudication—with PR metadata forwarded).

#### Directing Your AI Assistant (Recommended)
Prompt your assistant:
> *"Run pre-flight checks with title `feat(cli): add new flag (#123)`"*  
> *"Verify my changes before opening a PR"*

**What happens:** Your assistant activates the `pr-preflight` skill in `.agents/skills/pr-preflight/`, validates the proposed PR title against `.github/workflows/pr-title-lint.yml`, runs `./scripts/check.sh`, runs conditional checks when `.github/settings.json` or `.github/workflows/` are touched, and executes live `canon-clerk vet` against the `upstream/main` merge-base with `--pr-title` and optional `--pr-body-file` forwarded so the assistant can immediately self-adjudicate any contested cases (or pass `--audit` for full local `canon-clerk audit` + interactive HTML report).

#### Under the Hood & Manual Fallback
Under the hood, the assistant runs the composite script in `.agents/skills/pr-preflight/scripts/`:

```bash
# Default pre-flight (PR title lint + offline CI checks + fast live canon-clerk vet):
./.agents/skills/pr-preflight/scripts/preflight.sh \
  --pr-title "feat(cli): add new flag (#123)"

# Include drafted PR body so PR-description canons evaluate locally:
./.agents/skills/pr-preflight/scripts/preflight.sh \
  --pr-title "feat(cli): add new flag (#123)" \
  --pr-body-file /tmp/pr-body.md

# Opt into full local canon-clerk audit + interactive HTML report:
./.agents/skills/pr-preflight/scripts/preflight.sh \
  --pr-title "feat(cli): add new flag (#123)" --audit

# Forward extra CLI arguments directly to `canon-clerk vet` (or `audit` with `--audit`):
./.agents/skills/pr-preflight/scripts/preflight.sh \
  --pr-title "feat(cli): add new flag (#123)" -- --provider google

# Run deterministic checks only (disable live canon-clerk phase):
./.agents/skills/pr-preflight/scripts/preflight.sh \
  --pr-title "feat(cli): add new flag (#123)" --no-live

# Validate a candidate PR title standalone:
./scripts/check-pr-title.sh "feat(cli): add new flag (#123)"
```

Stage or commit new files before running `preflight.sh` so they appear in the merge-base diff. Passing `--pr-title` (and optionally `--pr-body` / `--pr-body-file`) ensures PR-metadata canons evaluate locally rather than being pruned.

### Benchmarking Stage Consistency & Flippers

When modifying `**/*.canon.md` canons, calibrating stage prompts (`src/apprise/prompt.rs`, `src/docket/prompt.rs`), or tuning batching and concurrency settings, run the multi-trial consistency harness ([`scripts/bench-consistency.sh`](../scripts/bench-consistency.sh)) to measure run-to-run status agreement, sample score standard deviation (`stdev`), wall-clock latency, and side-by-side flipper rationales (requiring `GEMINI_API_KEY` or host `config.json` credentials):

```bash
# Benchmark apprise across N=5 trials on a prospective target scope:
./scripts/bench-consistency.sh --stage apprise --intent "Add a new CLI flag for filtering output" src/cli

# Compare unbounded single-turn vs. batched configurations side-by-side and archive JSON:
./scripts/bench-consistency.sh --stage apprise --batch-size unbounded,15,25 \
  --intent "Add a new CLI flag for filtering output" src/cli \
  --output-json /tmp/apprise-consistency.json

# Benchmark docket across N=5 trials against an in-flight unified diff:
git diff upstream/main | ./scripts/bench-consistency.sh --stage docket --diff - --batch-size 15

# Emit structured JSON directly to stdout (or pass --include-stable to list unanimous canons):
./scripts/bench-consistency.sh --stage apprise --trials 5 --intent "Refactor parser" src/canon --json
```

The harness executes deterministic Branch A + Branch B setup (`intake` → `discover` → `validate` + `configure`) once, runs `N` isolated trials of the target heuristic stage, streams per-trial progress to `stderr`, and emits Markdown summary and flipper rationale tables (or structured `ConsistencyBenchReport` JSON) to `stdout`. See **[Consistency & Flipper Benchmarking](architecture/benchmarking.md)** for the underlying architectural contracts and stage support matrix.

---

## 4. Submitting a Pull Request

### Pushing to Your Fork

Push your feature branch to your personal fork (`origin`):

```bash
git push -u origin <issue-number>-<slug>
```

*(Because `remote.pushDefault` was configured to `origin` during setup, `git push` automatically targets your fork.)*

### Opening the PR

Open a Pull Request targeting `PAIR-code/canon-clerk:main`:

- **Via GitHub CLI:**
  ```bash
  gh pr create --web
  ```
  *(Or run `gh pr create` for an interactive terminal prompt.)*
- **Via Web UI:** Visit `https://github.com/PAIR-code/canon-clerk` where GitHub will offer a prompt to open a PR from your recently pushed branch.

### PR Title Expectations & Automated Linting

Under Canon Clerk's squash-and-merge policy, **your PR title directly becomes the commit message on `main`**, which drives automated changelogs and releases via Google's `release-please`.

* **PR Title Format:** Every PR title must adhere strictly to the Conventional Commit standard:
  ```text
  <type>(<scope>): <short description> (#<issue-number>)
  ```
  *Examples:*
  - `feat(cli): add streaming json output (#7)`
  - `spec(canons): define Exception and Remediation semantics (#3)`
  - `ci: add PR title linting workflow (#9)`
  - `docs: add development setup guide (#1)`

* **Local & Automated CI Validation:** Validate candidate titles locally before opening a PR with `./scripts/check-pr-title.sh "<title>"` (or automatically via `pr-preflight`), which parses the permitted types and scopes directly from [`.github/workflows/pr-title-lint.yml`](../.github/workflows/pr-title-lint.yml). CI also enforces the same workflow on every opened, edited, or synchronized PR; if the check fails, edit your PR title in GitHub to immediately clear it.

### Monitoring CI & Diagnosing Failures

Once your PR is open, continuous integration checks will run automatically:
- **Hermetic checks (`pull_request`):** `Rust / Lint, Test & Validate` (license headers, file-size bounds, canon corpus taxonomy, `fmt`, `clippy`, tests, and `validate --all-canons --max-warnings 0`) and `PR Title / Conventional Commits` run on all pull requests without repository secrets.
- **Live Canon Audit (`pull_request_target`):** `Canon Clerk / Canon Clerk Audit` ([`.github/workflows/canon-clerk.yml`](../.github/workflows/canon-clerk.yml)) checks out and builds the trusted `main` branch, invokes `canon-clerk audit --github-pr --publish-github-check --github-check-run-id "${CHECK_RUN_ID}" --on-missing-credentials skip --report-url ... --output-caseload caseload.json --log-file telemetry.jsonl` directly (ingesting the PR diff and metadata strictly as data via the GitHub REST API), attaches inline Check Run annotations directly onto the job's own Check Run (`Canon Clerk Audit`), writes the GFM/Mermaid report to `$GITHUB_STEP_SUMMARY`, renders `report.html` via `canon-clerk report`, and uploads `caseload.json`, `telemetry.jsonl`, `report.html`, and `pr-number.txt` for forensics. It runs automatically for repository maintainers (`OWNER`, `MEMBER`, `COLLABORATOR`, including triangular fork PRs), can be triggered on external contributor PRs by applying `canon-clerk: audit`, and is skipped natively (grey `Skipped` status) whenever `canon-clerk: skip` is applied.
- **Interactive HTML Report Publishing (`workflow_run`):** `Publish Audit Report` ([`.github/workflows/publish-audit-report.yml`](../.github/workflows/publish-audit-report.yml)) runs after `Canon Clerk` completes, downloads `report.html` from the forensics artifact without elevating `pull_request_target` permissions, publishes an immutable snapshot to `reports/pr-<number>/<run-id>/index.html` on `gh-pages` (with a latest redirect at `reports/pr-<number>/index.html`) for 1-click viewing from the audit summary, and prunes older per-run reports to retain the most recent 200.

#### Directing Your AI Assistant (Recommended)
Prompt your assistant:
> *"Check PR status"* or *"Why did CI fail on my PR?"*

**What happens:** Your assistant activates the `github-pr` skill:
1. Runs `pr-status.sh` to summarize check status, elapsed times, and check run URLs.
2. If checks failed, runs `pr-failed-logs.sh` to fetch diagnostic logs directly via the GitHub Actions REST endpoint (avoiding 404 errors on organization-injected security scans like Zizmor or Google GitHub Admin) and extracts high-signal error slices while shunting large logs (>8KB) to disk.

#### Under the Hood & Manual Fallback
Under the hood, the assistant runs the companion scripts in `.agents/skills/github-pr/scripts/`:

```bash
# Check status of the active branch's PR (or pass --watch to stream checks until completion)
./.agents/skills/github-pr/scripts/pr-status.sh [--watch] [pr-number]

# Inspect failing check logs and extract diagnostic error slices
./.agents/skills/github-pr/scripts/pr-failed-logs.sh [pr-number]
```

---

## 5. Cleaning Up Post-Merge

Because Canon Clerk uses squash-merging, tearing down a completed task requires four distinct operations across three surfaces (removing the directory, force-deleting the local branch with `-D`, deleting the remote tracking branch on your fork, and pruning worktree metadata).

### Directing Your AI Assistant (Recommended)

#### 1. Auditing Active Worktrees
Prompt your assistant:
> *"Audit active worktrees and check which branches are ready to clean up"*

**What happens:** The assistant runs `worktree-doctor.sh` to inspect all active worktrees, verify working copy status, and correlate branches against merged GitHub PRs.

#### 2. Tearing Down Merged Worktrees
Prompt your assistant:
> *"Clean up merged worktree for issue #18"* or *"Teardown completed branches"*

**What happens:** The assistant navigates to the `main` worktree and runs `worktree-finish.sh <branch>`, which removes the worktree, force-deletes the local branch, deletes the fork tracking branch, and prunes metadata.

---

### Under the Hood & Manual Fallback

Under the hood, the assistant runs the companion scripts:
```bash
# Audit active worktrees and merged PRs
./.agents/skills/git-worktree/scripts/worktree-doctor.sh

# Teardown completed worktree (run from main)
./.agents/skills/git-worktree/scripts/worktree-finish.sh <issue-number>-<slug>
```

If performing cleanup manually without the skill:
```bash
# Switch to the main worktree
cd ../main

# Remove the worktree directory
git worktree remove <issue-number>-<slug>

# Delete the local branch (using -D to handle squash merges)
git branch -D <issue-number>-<slug>

# Delete the branch on your remote fork (if not deleted by GitHub)
git push origin --delete <issue-number>-<slug>

# Prune stale worktree references
git worktree prune
```


