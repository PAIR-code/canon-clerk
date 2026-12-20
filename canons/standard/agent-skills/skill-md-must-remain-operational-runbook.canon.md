---
trigger-policy-chain:
  - allow: ".agents/skills/**/SKILL.md"
tags:
  - agent-skills
---
`SKILL.md` MUST be authored strictly as an operational runbook for the executing AI assistant, omitting background narratives, design rationale, and script authoring standards.

Rationale: Skills load directly into the assistant's active context during execution; narrative background dilutes attention and wastes tokens.
