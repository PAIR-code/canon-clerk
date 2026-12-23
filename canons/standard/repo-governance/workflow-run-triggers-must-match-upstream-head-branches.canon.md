---
trigger-policy-chain:
  - allow: ".github/workflows/**"
    match-str: "workflow_run"
inspect:
  - file_text
tags:
  - repo-governance
  - ci
---
GitHub Actions `workflow_run` branch filters MUST match the `head_branch` emitted by the referenced upstream workflow rather than filtering for a pull request's base branch.

Precedent: GitHub Actions Events That Trigger Workflows (`workflow_run`).

Rationale: GitHub Actions evaluates `workflow_run.branches` against the triggering run's `head_branch`; filtering for `main` when the upstream workflow runs on `pull_request` or `pull_request_target` silently drops every pull request event, leaving the downstream workflow permanently unreachable.

**Remediation:** Omit `branches:` from `on.workflow_run` when triggering on pull-request workflows (relying on the upstream workflow's base-branch filter), or restrict `branches:` only when the upstream workflow runs on `push` to those branches.
