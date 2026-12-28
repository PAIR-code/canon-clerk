---
trigger-policy-chain:
  - allow: all
    file-type: canon
inspect:
  - file_text
tags:
  - canon-authoring
---
Exception: A canon `Exception` clause MAY contain multiple logical connectives IFF each inner connective joins terms within a single cohesive noun phrase rather than branching distinct exemption conditions.

Precedent: ISO/IEC/IEEE 29148 (Singular Requirements); Canon Format Specification (§5).

Rationale: Nesting or mixing boolean branches inside a single `Exception` clause obscures which combination of conditions satisfies a waiver, degrading evaluation reliability and causing inconsistent verdicts.

**Remediation:** Split distinct exemption conditions into separate `Exception` directives (`MAY ... IF ...`), or split the underlying canon into separate `.canon.md` files (or propose a split during review) when the branches reflect disjoint governed constructs.
