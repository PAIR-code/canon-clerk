---
trigger-policy-chain:
  - allow: all
    file-type: canon
inspect:
  - file_text
tags:
  - canon-authoring
---
Exception: A canon invariant MAY conjoin terms IFF they form a single cohesive mechanism, noun phrase, or precondition rather than independent compliance obligations.

Precedent: ISO/IEC/IEEE 29148 (Singular Requirements); Canon Format Specification (§2, Atomic).

Rationale: The Caseload already composes separate canon files as a logical `AND`; bundling independent obligations into one file induces evaluation flakiness as models attend unevenly to subsets of the compound rule.

**Remediation:** Split each independent obligation into its own atomic `.canon.md` file (or propose a split during review) rather than compressing multiple requirements into one invariant clause.
