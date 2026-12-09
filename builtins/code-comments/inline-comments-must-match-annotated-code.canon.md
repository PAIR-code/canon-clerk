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
Inline implementation comments describing control flow, behavior, edge cases, or invariants MUST factually match the code they annotate.

Precedent: *Code Complete* (McConnell); *The Pragmatic Programmer* (Hunt & Thomas); Google Style Guides.
