---
trigger-policy-chain:
  - allow: "**/*.canon.md"
inspect:
  - diff
tags:
  - canon-authoring
---
Canon `Exception` clauses MUST state verifiable exemption criteria without illustrative example lists.

Exception: An `Exception` clause MAY enumerate concrete tokens IFF those tokens constitute a closed or canonical syntactic set governed directly by the exemption.

Precedent: Canon Format Specification (§5).

Rationale: Forward-pass exception screeners (`vet`) and auditors can fixate on enumerated examples as a soft closed set (rejecting legitimate unlisted exemptions) while lexical overlap primes false exception claims.

**Remediation:** Replace the illustrative example list with the objective criterion that makes an exemption verifiable, or split distinct exemption categories into separate `Exception` clauses.
