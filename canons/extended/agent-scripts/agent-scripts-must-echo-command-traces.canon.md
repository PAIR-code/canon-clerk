---
trigger-policy-chain:
  - deny: "**/*.md"
  - allow: ".agents/skills/**"
tags:
  - agent-scripts
---
Agent skill scripts MUST echo their external commands when executed.

Rationale: AI coding assistants execute scripts within non-interactive shells; echoing external command invocations via scoped tracing around external calls or a lightweight command-echo helper (rather than blanket global `set -x` over internal argument parsing and environment setup) provides auditable evidence of execution without wasting stdout truncation budget on script plumbing.
