---
trigger-policy-chain:
  - allow: "**/*.canon.md"
inspect:
  - file_text
tags:
  - canon-authoring
---
Exception: A canon `Exception` clause MAY contain multiple logical connectives IFF each inner connective joins terms within a single cohesive noun phrase rather than branching distinct exemption conditions.

Precedent: ISO/IEC/IEEE 29148 (Singular Requirements); Canon Format Specification (§5).

Rationale: Nesting or mixing boolean branches inside a single `Exception` clause forces forward-pass exception screeners (`vet`) and auditors to evaluate compound logic trees in one pass, causing inconsistent waiver verdicts.

**Remediation:** Split distinct exemption conditions into separate `Exception` directives (`MAY ... IF ...`), or split the underlying canon into separate `.canon.md` files (or propose a split during review) when the branches reflect disjoint governed constructs.
