---
trigger-policy-chain:
  - allow: all
    file-type: programming
inspect:
  - file_text
tags:
  - code-comments
---
Exception: Inline comments MAY summarize adjacent syntax IFF acting as high-level phase headers in multi-step algorithms or translating dense pattern-matching, bit-level, or wire-layout expressions.

Precedent: John Ousterhout (*A Philosophy of Software Design*, Ch. 13).

Rationale: Mechanically echoing what adjacent syntax already expresses adds visual noise without conveying intent, rationale, or invariants, and drifts when code changes.
