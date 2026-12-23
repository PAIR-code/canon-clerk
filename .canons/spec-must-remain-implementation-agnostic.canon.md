---
trigger-policy-chain:
  - allow: "SPEC.md"
inspect:
  - file_text
tags:
  - internal
  - repo-governance
---
Normative clauses, grammars, and compatibility contracts in `SPEC.md` MUST define portable behavioral semantics without prescribing host-implementation internals or build-time packaging mechanisms.

Exception: Normative clauses in `SPEC.md` MAY cite external interoperability standards or syntax specifications IFF the reference defines portable parsing or matching semantics without mandating a host-language library or runtime crate.

Precedent: Information Hiding (Parnas, 1972); W3C Specification Design Principles; IETF Normative Specification Practices.

Rationale: Coupling the normative specification to host-language crates, build scripts, compile-time embedding, or internal storage layouts conflates specification with implementation and forces spec churn whenever internal architecture evolves.

**Remediation:** Keep `SPEC.md` focused on observable contracts and move host-implementation details and packaging mechanics to `docs/architecture/`.
