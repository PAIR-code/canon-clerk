---
trigger-policy-chain:
  - allow: "SPEC.md"
inspect:
  - diff
tags:
  - internal
  - repo-governance
---
`SPEC.md` MUST NOT contain Markdown links to downstream repository files (such as `docs/`, `src/`, `builtins/`, or `README.md`).

Rationale: `SPEC.md` is the upstream normative standard; downstream repository documents may link up to it, but outbound repo links invert the dependency direction and break portability.

**Remediation:** Inline any normative rule directly in `SPEC.md` and place cross-references from downstream documents (such as `docs/architecture/`) pointing upstream to `SPEC.md`.
