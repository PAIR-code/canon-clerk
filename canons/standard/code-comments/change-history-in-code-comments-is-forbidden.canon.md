---
trigger-policy-chain:
  - allow: all
    file-type: programming
inspect:
  - file_text
tags:
  - code-comments
---
Code comments MUST describe the current code and its invariants rather than narrating diffs, edits, or historical changes.

Precedent: Google Style Guides; Git version-control hygiene.
