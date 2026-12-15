---
trigger-policy-chain:
  - allow: "SPEC.md"
inspect:
  - diff
tags:
  - internal
  - repo-governance
---
`SPEC.md` MUST specify portable normative grammars, behavioral semantics, and compatibility contracts without prescribing host-implementation internals or build-time packaging mechanisms.

Exception: `SPEC.md` MAY name external interoperability standards or syntax flavors to anchor normative parsing or matching semantics.

Precedent: Information Hiding (Parnas, 1972); W3C Specification Design Principles; IETF Normative Specification Practices.

Rationale: Coupling the normative specification to host-language crates, build scripts, compile-time embedding, or internal storage layouts conflates specification with implementation and forces spec churn whenever internal architecture evolves.

**Remediation:** Keep `SPEC.md` focused on observable contracts and move host-implementation details and packaging mechanics to `docs/architecture/`.
