---
trigger-policy-chain:
  - allow: all
    file-type: canon
inspect:
  - file_text
tags:
  - canon-authoring
---
Exception: A canon invariant MAY use `or` IFF it joins equivalent phrasings or sub-parts of a single cohesive mechanism rather than distinct compliance paths.

Precedent: Canon Format Specification (§5).

Rationale: `Exception` directives provide structured logical `OR` with verifiable conditional clauses; embedding branching compliance paths inside the invariant clause conflates primary policy with exemptions and blurs audit verdicts.

**Remediation:** State one primary obligation and move each alternate compliance path into a verifiable `Exception` directive (`MAY ... IFF ...` for one exception; `MAY ... IF ...` for multiple), or split disjoint compliance regimes into separate `.canon.md` files (or propose a split during review) rather than rephrasing the disjunction in place.
