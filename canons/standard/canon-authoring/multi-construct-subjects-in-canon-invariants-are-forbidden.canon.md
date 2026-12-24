---
trigger-policy-chain:
  - allow: "**/*.canon.md"
inspect:
  - file_text
tags:
  - canon-authoring
---
Exception: A canon invariant's grammatical subject MAY join multiple syntactic terms IFF those terms denote equivalent cross-language synonyms or sub-parts of one cohesive construct governed by identical obligations.

Precedent: ISO/IEC/IEEE 29148 (Singular Requirements); Canon Format Specification (§2, Atomic).

Rationale: Enumerating distinct governed constructs in a single invariant subject masks separate construct-scoped rules as one umbrella policy, inducing uneven attention and false-positive screening in forward-pass decision models.

**Remediation:** Split distinct governed constructs into separate construct-scoped `.canon.md` files (or propose a split during review), or replace the enumeration with a single precise domain term when one cohesive concept governs every listed construct identically.
