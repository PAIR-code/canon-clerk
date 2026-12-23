---
trigger-policy-chain:
  - allow: all
    file-type: programming
inspect:
  - file_text
tags:
  - code-comments
---
Exception: Commented code snippets MAY appear IFF they are illustrative usage examples embedded inside documentation comments.

Precedent: *Clean Code* (Martin); Google Style Guides.
