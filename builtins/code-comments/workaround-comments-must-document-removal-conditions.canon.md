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
Workaround and `HACK` comments MUST identify the upstream defect, platform quirk, or external constraint being worked around and the condition under which the workaround can be removed.

Precedent: Chesterton's Fence; Google Style Guides.
