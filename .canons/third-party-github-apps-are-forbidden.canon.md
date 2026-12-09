---
trigger-policy-chain:
  - allow: ".github/**"
  - allow: "docs/**"
tags:
  - internal
  - repo-governance
---
Repository automation MUST rely exclusively on first-party GitHub Actions (`actions/*`) or native platform tools (`gh`).
