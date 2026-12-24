---
trigger-policy-chain:
  - allow: ".agents/skills/**/SKILL.md"
tags:
  - agent-skills
---
Prompt activation triggers already declared in `SKILL.md` frontmatter `description:` are forbidden in the `SKILL.md` body.

Precedent: Agent Skills Specification (`SKILL.md` progressive disclosure).

Rationale: Skill activation is driven by frontmatter metadata; duplicating triggers in the body wastes assistant context without aiding runtime execution.
