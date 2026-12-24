---
trigger-policy-chain:
  - allow: all
    file-type: programming
inspect:
  - file_text
tags:
  - code-comments
---
Precedent: Google Style Guides; Git version-control hygiene.

Rationale: Version control already tracks edit history and diff context; recording past changes in source comments ages quickly and obscures the code's current invariants.
