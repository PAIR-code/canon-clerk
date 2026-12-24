---
trigger-policy-chain:
  - allow: all
    file-type: programming
inspect:
  - file_text
tags:
  - api-design
---
Duplicate inline default literal values MUST NOT be repeated across module or package boundaries.

Exception: Primitive literals representing universal language idioms MAY appear inline IFF the literal denotes an intrinsic identity value rather than a configurable domain default or threshold.

Precedent: Single Source of Truth (SSOT); DRY (Hunt & Thomas, *The Pragmatic Programmer*).

Rationale: Duplicating default literal values causes configuration drift across CLI option definitions, runtime evaluators, and test fixtures when defaults evolve.

**Remediation:** Define each configurable default or fallback pattern once as an exported constant in its governing module and import it at call sites.
