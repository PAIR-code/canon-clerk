---
trigger-policy-chain:
  - allow: all
    file-type: canon
inspect:
  - file_text
tags:
  - canon-authoring
---
Exception: A canon invariant MAY include a contrastive negative clause IFF it disambiguates an otherwise broad positive term by identifying a distinct failure mode rather than restating the logical complement of the positive obligation.

Precedent: Canon Format Specification (§1.4); Strunk & White (*The Elements of Style*, Rule 17).

Rationale: Appending a tautological complement clause to an already-exclusive positive obligation inflates token count and introduces extraneous negative phrasing that can confuse relevance screening without adding normative constraint.

**Remediation:** Delete the redundant negative clause when the positive obligation already entails it, or move genuine scope carve-outs into a formal `Exception` directive.
