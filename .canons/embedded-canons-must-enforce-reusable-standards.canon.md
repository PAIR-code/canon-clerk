---
trigger-policy-chain:
  - allow: "canons/**"
    file-type: canon
inspect:
  - file_text
tags:
  - internal
  - repo-governance
---
Canon invariants MUST enforce reusable engineering standards applicable across adopting repositories rather than project-specific workflows or repository-local conventions.

Rationale: Embedded canons ship inside the binary as portable `standard:*` and `extended:*` rule packs for external adoption; project-specific rules break portability.

**Remediation:** Relocate repository-specific rules to `.canons/` with the `internal` tag, or generalize the invariant so it holds for any repository adopting that domain.
