---
trigger-policy-chain:
  - allow: "docs/architecture/**/*.md"
exists:
  - "docs/architecture/**"
inspect:
  - diff
tags:
  - internal
  - architecture
  - repo-governance
---
Hardcoded numeric defaults and internal tuning constants defined in repository source code MUST NOT appear in architecture documentation under `docs/architecture/**`.

Exception: Code-defined numeric constants MAY appear in architecture documentation IFF they appear inside a single authoritative specification table whose code parity is verified by an automated test or generator.

Precedent: Single Source of Truth (SSoT); Don't Repeat Yourself (DRY, Hunt & Thomas, The Pragmatic Programmer).

Rationale: Hardcoded code-owned numbers in conceptual architecture prose silently skew as implementation constants evolve, turning living architecture documents into misleading specifications.
