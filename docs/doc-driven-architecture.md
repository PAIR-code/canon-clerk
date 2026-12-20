# Doc-Driven Architecture (DDA)

**Doc-Driven Architecture (DDA)** is Canon Clerk's engineering methodology for specifying architectural contracts—pipeline schemas, CLI flags, exit codes, and stage invariants—in living documentation before writing implementation code.

## Living Specs as the Single Source of Truth

Rather than maintaining external specification silos or one-off design documents that drift after launch, Canon Clerk keeps authoritative contracts directly in the repository under [`docs/architecture/`](architecture.md) and [`SPEC.md`](../SPEC.md).

- **Contract before code:** Substantive behavioral changes begin by revising the affected architectural contract, making every interface shift explicit in the Git diff against `upstream/main`.
- **Atomic baselining:** Specification updates and their fulfilling code and tests land together when a pull request squash-merges to `main`, keeping documentation synchronized with production behavior.
- **Cold-read clarity for AI agents:** Because AI coding assistants read the repository's contracts directly before planning or editing code, keeping specifications authoritative and co-located eliminates out-of-band context lookup.

## Related Documentation

- [Architecture & The Caseload Pipeline](architecture.md) — Index of the living architectural contracts.
- [Development Workflow](development-workflow.md#doc-driven-architecture-dda) — Step-by-step DDA contributor progression.
- [Conventional Commit & Label Taxonomy Reference](conventional-commits.md) — `spec(<surface>):` commit type semantics.
