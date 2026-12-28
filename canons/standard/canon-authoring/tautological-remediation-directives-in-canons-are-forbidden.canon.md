---
trigger-policy-chain:
  - allow: all
    file-type: canon
inspect:
  - file_text
tags:
  - canon-authoring
---
A `Remediation` directive that merely translates the invariant into an imperative instruction without introducing repair guidance not already inferrable from the invariant is forbidden.

Precedent: Canon Format Specification (§5).

Rationale: Tautological remediation restates compliance without assisting the author while inflating prompt context.

**Remediation:** Omit the `Remediation` directive when compliance is self-explanatory from the invariant; retain it only to state a non-obvious refactoring strategy or branching decision criterion.
