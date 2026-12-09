---
trigger-policy-chain:
  - allow: "**/*.{bash,c,cjs,cpp,cs,ex,exs,go,h,hpp,java,js,jsx,kt,lua,mjs,php,py,rb,rs,scala,sh,swift,ts,tsx,zig,zsh}"
  - allow: all
    match-regex: "^#!/"
inspect:
  - diff
tags:
  - code-comments
---
Inline implementation comments MUST convey non-obvious intent, rationale, invariants, or trade-offs rather than mechanically restating what the adjacent syntax already expresses.

Exception: Inline comments MAY summarize adjacent syntax IFF acting as high-level phase headers in multi-step algorithms or translating dense regular expressions, bitmasks, or wire layouts.

Precedent: John Ousterhout (*A Philosophy of Software Design*, Ch. 13).
