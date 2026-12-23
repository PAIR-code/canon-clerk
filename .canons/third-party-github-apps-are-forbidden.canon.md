---
trigger-policy-chain:
  - allow: ".github/**"
inspect:
  - file_text
tags:
  - internal
  - repo-governance
---
Rationale: Third-party GitHub Apps hold persistent repository-level installation permissions outside individual workflow runs and cannot be commit-SHA pinned, expanding supply-chain and token-exposure risk.

**Remediation:** Replace third-party GitHub App integrations with native GitHub Actions workflows using `GITHUB_TOKEN` or `gh`.
