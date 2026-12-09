---
trigger-policy-chain:
  - allow: "packages/**"
  - allow: "crates/**"
  - allow: "modules/**"
  - allow: "**/*.test.*"
  - allow: "**/*.spec.*"
  - allow: "**/*_test.*"
  - allow: "**/test_*.py"
  - allow: "**/tests/**"
inspect:
  - diff
tags:
  - testing
  - architecture
---
Hermetic integration tests verifying package entrypoints, binary CLI routers, or distribution bundling MUST remain colocated within that package's test suite rather than relocated to external test workspaces.

Precedent: Principle of Cohesion (Yourdon & Constantine); Colocation.

Rationale: Colocating tests that verify packaging, argument dispatch, and process exit codes allows localized changes to be validated independently without cross-package test orchestration.
