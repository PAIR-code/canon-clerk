---
trigger-policy-chain:
  - deny: "**/*.md"
  - allow: ".agents/skills/**"
tags:
  - agent-scripts
---
Heuristic regular expressions or error-guessing filters that truncate diagnostic outputs are forbidden in agent skill scripts.

Rationale: Heuristic log filtering conceals unexpected failure modes and context; assistants require authentic output streams or persisted temp files for accurate diagnosis.
