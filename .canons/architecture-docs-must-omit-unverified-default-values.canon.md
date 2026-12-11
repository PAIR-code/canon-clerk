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
Architecture documentation under `docs/architecture/**` MUST omit hardcoded numeric default values for configurable parameters.

Exception: Architecture documentation MAY include numeric default values IFF they appear inside a single authoritative specification table whose code parity is verified by an automated test or generator.

Precedent: Single Source of Truth (SSoT); Don't Repeat Yourself (DRY, Hunt & Thomas, The Pragmatic Programmer).

Rationale: Hardcoded numeric defaults in prose silently skew as tuning constants evolve, turning living architecture documents into misleading specifications.
