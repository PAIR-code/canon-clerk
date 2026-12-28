---
trigger-policy-chain:
  - allow: all
    file-type: programming
inspect:
  - file_text
tags:
  - architecture
---
Hardcoded declarative catalog entry identifiers in application code are forbidden.

Exception: Application code MAY reference a specific catalog entry identifier IF the identifier is a specification-mandated protocol sentinel defined outside the catalog schema.

Exception: Application code MAY reference a specific catalog entry identifier IF serving as a bootstrap fallback when catalog data is unavailable.

Exception: Test suites MAY reference concrete catalog entry identifiers IF verifying catalog behavior.

Precedent: Data-Driven Programming (Eric S. Raymond, *The Art of Unix Programming*, Ch. 9); Single Source of Truth (Hunt & Thomas, *The Pragmatic Programmer*); Open/Closed Principle (Meyer; Martin).

Rationale: Entry-specific identifiers hardcoded in imperative code silently diverge when catalog entries are renamed, removed, or extended, forcing coordinated code edits that defeat the data-driven contract.

**Remediation:** Derive behavior generically from the loaded catalog data and schema metadata rather than branching on specific entry identifiers in code.
