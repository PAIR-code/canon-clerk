---
trigger-policy-chain:
  - deny: "**/*.md"
  - allow: ".agents/skills/**"
tags:
  - agent-scripts
---
Agent skill scripts MUST stream unmodified underlying tool outputs directly to stdout and stderr rather than synthesizing custom reporting dashboards or re-formatting output.

Exception: A failing or final script step MAY redirect unmodified tool output to a temporary file IF enforcing output-size shunting bounds and emitting a raw tail alongside the temporary file path.

Exception: A passing intermediate step in a multi-step script MAY redirect unmodified tool output to a temporary file IF enforcing output-size shunting bounds and emitting the temporary file path.

Rationale: AI coding assistants read standard CLI output natively; re-parsing tool outputs into bespoke dashboards adds latency, creates maintenance overhead, and corrodes agent confidence in the output, whereas keeping passing intermediate shunted steps compact preserves stdout budget for final verdicts in multi-step scripts.
