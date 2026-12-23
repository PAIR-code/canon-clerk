---
trigger-policy-chain:
  - allow: "openspec/changes/**/specs/**"
  - allow: "openspec/specs/**"
exists:
  - "openspec/**"
inspect:
  - file_text
tags:
  - openspec
  - architecture
---
OpenSpec capabilities under `openspec/specs/` MUST represent cohesive domain behaviors or entities rather than mirroring physical code package or directory names.

Precedent: Domain-Driven Design Bounded Contexts (Evans); Living Documentation (Martraire).

Rationale: Mapping specifications to ephemeral code packaging couples living contracts to physical refactors and obscures enduring domain boundaries.
