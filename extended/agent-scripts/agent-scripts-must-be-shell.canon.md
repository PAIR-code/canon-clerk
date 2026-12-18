---
trigger-policy-chain:
  - deny: "**/*.md"
  - allow: ".agents/skills/**"
tags:
  - agent-scripts
---
Agent skill scripts MUST be implemented exclusively in POSIX Bourne Shell (`*.sh`).

Precedent: POSIX.1-2017 Shell Command Language (IEEE Std 1003.1).

Rationale: AI coding assistants execute scripts across minimal environments without specialized runtimes; standardizing on POSIX shell guarantees predictable, dependency-light execution.
