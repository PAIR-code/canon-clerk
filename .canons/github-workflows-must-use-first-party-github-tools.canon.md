---
trigger-policy-chain:
  - allow: ".github/workflows/**"
  - allow: ".github/scripts/**"
inspect:
  - diff
tags:
  - internal
  - repo-governance
---
GitHub Actions workflow steps and CI automation scripts MUST rely exclusively on first-party GitHub Actions (`actions/*`) or native platform tools (`gh`).

Rationale: Third-party GitHub Apps and external Actions expand supply-chain attack surface and token-exposure risk across repository workflows.
