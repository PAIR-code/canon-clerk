---
trigger-policy-chain:
  - allow: all
    file-type: canon
inspect:
  - file_text
tags:
  - canon-authoring
---
Exception: A canon invariant clause MAY specify a numeric threshold IFF the bound is mandated by an external governing standard, protocol specification, or explicit platform contract.

Rationale: Numeric caps vary across tools and time, coupling semantic rules to brittle heuristics that belong in advisory `Rationale`/`Remediation` notes, project config, or deterministic linters.
