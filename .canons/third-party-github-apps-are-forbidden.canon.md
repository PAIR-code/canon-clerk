---
trigger-policy-chain:
  - allow: ".github/**"
  - allow: "docs/**"
tags:
  - internal
  - repo-governance
---
Repository automation MUST rely exclusively on first-party GitHub Actions (`actions/*`) or native platform tools (`gh`).

Rationale: Third-party GitHub Apps and external Actions expand supply-chain attack surface and token-exposure risk across repository workflows.
