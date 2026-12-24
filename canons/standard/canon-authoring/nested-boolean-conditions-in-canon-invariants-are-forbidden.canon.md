---
trigger-policy-chain:
  - allow: "**/*.canon.md"
inspect:
  - file_text
tags:
  - canon-authoring
---
Exception: A canon invariant MAY contain multiple logical connectives IFF each inner connective joins terms within a single cohesive noun phrase rather than branching distinct propositions.

Precedent: ISO/IEC/IEEE 29148 (Singular Requirements); Canon Format Specification (§2, Atomic; §5).

Rationale: Combining nested or mixed boolean conditions across distinct propositions forces forward-pass decision models to evaluate multi-level logic trees in a single judgment pass, degrading discriminative accuracy and inducing evaluation flakiness.

**Remediation:** Decompose nested boolean logic by splitting independent conditions into separate atomic `.canon.md` files (logical `AND`) and separate verifiable `Exception` directives (logical `OR`), or propose a split during review rather than rewording the compound clause in place.
