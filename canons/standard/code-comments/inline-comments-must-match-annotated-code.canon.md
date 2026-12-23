---
trigger-policy-chain:
  - allow: all
    file-type: programming
inspect:
  - file_text
tags:
  - code-comments
---
Inline implementation comments describing control flow, behavior, edge cases, or invariants MUST factually match the code they annotate.

Precedent: *Code Complete* (McConnell); *The Pragmatic Programmer* (Hunt & Thomas); Google Style Guides.
