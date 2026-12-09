---
trigger-policy-chain:
  - allow: "**"
inspect:
  - diff
tags:
  - code-comments
---
Code comments MUST describe the current code and its invariants rather than narrating diffs, edits, or historical changes.

Precedent: Google Style Guides; Git version-control hygiene.
