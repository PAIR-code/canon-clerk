---
trigger-policy-chain:
  - allow: "**/*.canon.md"
inspect:
  - file_text
tags:
  - canon-authoring
---
Hardcoded numeric thresholds are forbidden in canon invariants, whether stated in the body or derived from the filename or heading when the body omits an invariant clause.

Exception: A canon invariant clause MAY specify a numeric threshold IFF the bound is mandated by an external governing standard, protocol specification, or explicit platform contract.

Rationale: Numeric caps vary across tools and time, coupling semantic rules to brittle heuristics that belong in advisory `Rationale`/`Remediation` notes, project config, or deterministic linters.
