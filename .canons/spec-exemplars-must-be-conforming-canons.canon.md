---
trigger-policy-chain:
  - allow: "SPEC.md"
references:
  - "canons/standard/canon-authoring/**"
inspect:
  - file_text
tags:
  - internal
  - canon-authoring
---
Markdown code block exemplars illustrating canon tiers, syntax forms, and directives in `SPEC.md` MUST conform to all active `canon-authoring` invariants.

Rationale: Frontier reasoning models and human contributors treat living standard exemplars as canonical few-shot training patterns; non-conforming exemplars propagate semantic defects and syntactic anti-patterns across downstream repositories.