# CI Pipeline Reference

Pull requests targeting `PAIR-code/canon-clerk:main` execute three GitHub Actions workflow tiers separated by trust boundary and secret access.

## 1. Hermetic Checks (`pull_request`)

Runs automatically on every pull request (including external forks) with zero repository secrets:

| Check Name | Workflow | Scope |
| :--- | :--- | :--- |
| **`Rust / Lint, Test & Validate`** | [`.github/workflows/ci.yml`](../.github/workflows/ci.yml) | License headers, file-size bounds, canon corpus taxonomy, `cargo fmt`, `cargo clippy`, unit/integration tests, and `canon-clerk validate --all-canons --max-warnings 0`. |
| **`PR Title / Conventional Commits`** | [`.github/workflows/pr-title-lint.yml`](../.github/workflows/pr-title-lint.yml) | Validates the pull request title against the [Conventional Commit & Label Taxonomy Reference](conventional-commits.md) on open, edit, and synchronize events. |

## 2. Live Canon Audit (`pull_request_target`)

- **Check Name:** `Canon Clerk / Canon Clerk Audit`
- **Workflow:** [`.github/workflows/canon-clerk.yml`](../.github/workflows/canon-clerk.yml)
- **Trust Boundary:** Checks out and builds the trusted `main` branch, then invokes `canon-clerk audit --github-pr --publish-github-check --github-check-run-id "${CHECK_RUN_ID}" --on-missing-credentials skip --report-url ... --output-caseload caseload.json --log-file telemetry.jsonl`, ingesting the PR diff and metadata strictly as data via the GitHub REST API.
- **Outputs:**
  - Inline Check Run annotations attached to the `Canon Clerk Audit` Check Run.
  - GitHub-Flavored Markdown (GFM) and Mermaid pipeline summary written to `$GITHUB_STEP_SUMMARY`.
  - Rendered `report.html` (via `canon-clerk report`) plus forensics artifacts (`caseload.json`, `telemetry.jsonl`, `report.html`, `pr-number.txt`).
- **Execution Policy:**
  - Runs automatically for repository maintainers (`OWNER`, `MEMBER`, `COLLABORATOR`), including triangular fork PRs.
  - Runs on external contributor PRs when a maintainer applies the `canon-clerk: audit` label.
  - Skips natively (grey `Skipped` status) when the `canon-clerk: no-audit` label is applied.

## 3. Interactive HTML Report Publishing (`workflow_run`)

- **Check Name:** `Publish Audit Report`
- **Workflow:** [`.github/workflows/publish-audit-report.yml`](../.github/workflows/publish-audit-report.yml)
- **Behavior:** Triggers after `Canon Clerk` completes, downloads `report.html` from the forensics artifact without elevating `pull_request_target` permissions, publishes an immutable snapshot to `reports/pr-<number>/<run-id>/index.html` on `gh-pages` (with a latest redirect at `reports/pr-<number>/index.html`), and prunes older per-run snapshots to retain the most recent 200.

## 4. Live Issue Advisory (`issues`)

- **Job Name:** `Canon Clerk Issue Advisory / Canon Clerk Advise`
- **Workflow:** [`.github/workflows/canon-clerk-issue-advise.yml`](../.github/workflows/canon-clerk-issue-advise.yml)
- **Trust Boundary:** Checks out and builds the trusted default branch, then invokes `canon-clerk advise --github-issue --publish-github-issue-comment --output-caseload advise-caseload.json --log-file telemetry.jsonl` with least-privilege `permissions: { contents: read, issues: write }` and job-level per-issue concurrency (`cancel-in-progress: true`).
- **Outputs:**
  - Idempotent, replaceable sticky Markdown advisory comment (`<!-- canon-clerk-advisory -->`) on the issue with a direct job-log provenance footer.
  - Forensics artifacts (`advise-caseload.json`, `telemetry.jsonl`).
- **Execution Policy:**
  - Runs automatically on `opened`, `edited`, and `reopened` for repository maintainers (`OWNER`, `MEMBER`, `COLLABORATOR`).
  - Runs on external contributor issues (or manually re-triggers) when a maintainer applies the `canon-clerk: advise` label; unrelated triage label churn is ignored.
  - Skips natively when the `canon-clerk: no-advise` label is applied.

## 5. Automation Label Taxonomy

Canon Clerk's GitHub workflows use a symmetric 4-label `canon-clerk: (no-)(audit|advise)` taxonomy defined in [`.github/labels.yml`](../.github/labels.yml):

| Label | Surface | Effect |
| :--- | :--- | :--- |
| `canon-clerk: audit` | Pull Request | Opts in an external contributor PR to `Canon Clerk Audit`. |
| `canon-clerk: no-audit` | Pull Request | Skips `Canon Clerk Audit` natively (also the default for bare `--github-bypass-label`). |
| `canon-clerk: advise` | Issue | Opts in an external contributor issue (or manually re-triggers) `Canon Clerk Issue Advisory`. |
| `canon-clerk: no-advise` | Issue | Skips `Canon Clerk Issue Advisory` natively. |

## Related Documentation

- [Development Workflow](development-workflow.md#monitoring-ci--diagnosing-failures) — Checking PR status and retrieving failing CI logs.
- [GitHub Platform Adapter & Checks Publication](architecture/github.md) — Native `--github-pr` ingestion and Checks REST API contract.
