---
trigger-policy-chain:
  - allow: all
    file-type: test-code
inspect:
  - file_text
tags:
  - testing
---
Hardcoded exact cardinality assertions against extensible production collections in tests are forbidden.

Exception: A test MAY assert an exact collection cardinality IFF verifying a fixed protocol invariant whose arity is immutable by specification.

Precedent: *Software Engineering at Google* (Ch. 12, "Unit Testing"); Connascence of Value (Meilir Page-Jones).

Rationale: Hardcoding the current size of an extensible production collection couples test stability to routine additions, causing brittle change-detector failures without catching behavioral regressions.

**Remediation:** Assert behavioral membership, schema validity, or minimum non-emptiness against production collections, and reserve exact cardinality assertions for dedicated synthetic fixtures defined within the test.
