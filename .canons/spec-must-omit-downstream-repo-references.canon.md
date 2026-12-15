---
trigger-policy-chain:
  - allow: "SPEC.md"
inspect:
  - diff
tags:
  - internal
  - repo-governance
---
`SPEC.md` MUST NOT contain Markdown links or unlinked path references to downstream repository files or internal source directories.

Exception: `SPEC.md` MAY reference workspace paths IFF those paths are normative user-facing conventions defined by the specification itself rather than repository-internal implementation files.

Precedent: Dependency Inversion Principle (Martin, 1996); ISO/IEC Directives Part 2 (Normative References).

Rationale: `SPEC.md` is the upstream normative standard; downstream repository documents may reference it, but outbound links or bare paths to repository internals (`docs/`, `src/`, `builtins/`, `scripts/`, `README.md`) invert the dependency direction and break specification portability.

**Remediation:** Describe concepts normatively inside `SPEC.md` without citing repository-internal paths, and place cross-references from downstream documents (such as `docs/architecture/`) pointing upstream to `SPEC.md`.
