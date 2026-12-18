---
trigger-policy-chain:
  - deny: "**/*.md"
  - allow: ".agents/skills/**"
tags:
  - agent-scripts
---
Agent skill scripts MUST be written purely in POSIX shell syntax. Scripts MUST NOT embed or evaluate inlined programs in secondary language interpreters.

Precedent: POSIX.1-2017 Shell Command Language (IEEE Std 1003.1).

Rationale: Embedding secondary language runtimes inside shell scripts introduces hidden interpreter dependencies, sidesteps language-specific linting, and obscures failure modes in non-interactive agent environments.
