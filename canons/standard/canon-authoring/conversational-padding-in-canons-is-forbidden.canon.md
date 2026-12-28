---
trigger-policy-chain:
  - allow: "**/*.canon.md"
inspect:
  - file_text
tags:
  - canon-authoring
---
Precedent: Canon Format Specification (§1.4); Strunk & White (*The Elements of Style*, Rule 17).

Rationale: Because canons are consumed by AI evaluators, throat-clearing lead-ins, rhetorical hedging, and zero-signal filler consume attention budget without supplying normative constraint or analytical signal.

**Remediation:** Delete rhetorical lead-ins and zero-signal filler so each directive states its normative rule, trade-off, or concrete fix directly.
