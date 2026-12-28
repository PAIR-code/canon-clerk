---
trigger-policy-chain:
  - allow: all
    file-type: canon
inspect:
  - file_text
tags:
  - canon-authoring
---
Exception: An invariant clause MAY enumerate concrete tokens IFF those tokens constitute a closed or canonical syntactic set governed directly by the rule.

Precedent: Canon Format Specification (§5).

Rationale: Forward-pass relevance discriminators can fixate on enumerated examples as a soft closed set (inducing false negatives on unlisted instances) while lexical overlap with listed examples primes false-positive activation on unrelated diffs.

**Remediation:** Replace the illustrative example list with a precise domain term if the examples instantiate one cohesive concept, or decompose the rule into disjoint, construct- or language-scoped atomic canons if the examples span distinct syntactic mechanisms.
