---
trigger-policy-chain:
  - allow: all
    file-type: programming
inspect:
  - file_text
tags:
  - code-comments
---
Exception: Inline comments MAY summarize adjacent syntax IFF acting as high-level phase headers in multi-step algorithms.

Exception: Inline comments MAY summarize adjacent syntax IFF translating dense pattern-matching, bit-level, or wire-layout expressions.

Precedent: John Ousterhout (*A Philosophy of Software Design*, Ch. 13).
