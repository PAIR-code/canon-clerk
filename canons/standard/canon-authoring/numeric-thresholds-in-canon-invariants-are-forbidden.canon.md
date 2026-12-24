---
trigger-policy-chain:
  - allow: "**/*.canon.md"
inspect:
  - file_text
tags:
  - canon-authoring
---
Canon invariants, whether stated in the body or derived from the filename or heading when the body omits an invariant clause, MUST express quantitative bounds conceptually rather than hardcoding numeric thresholds.

Exception: A canon invariant clause MAY specify a numeric threshold IFF the bound is mandated by an external governing standard, protocol specification, or explicit platform contract (e.g., a cryptographic key-length floor, a protocol payload limit, or a fixed forge API pagination cap).

Rationale: Numeric caps vary across tools and time, coupling semantic rules to brittle heuristics that belong in advisory `Rationale`/`Remediation` notes, project config, or deterministic linters.
