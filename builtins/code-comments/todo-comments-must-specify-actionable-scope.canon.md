---
trigger-policy-chain:
  - allow: "**/*.{bash,c,cjs,cpp,cs,ex,exs,go,h,hpp,java,js,jsx,kt,lua,mjs,php,py,rb,rs,scala,sh,swift,ts,tsx,zig,zsh}"
    match-regex: "(?i)\\b(TODO|FIXME)\\b"
  - allow: all
    match-regex: "(?s)^#!/.*(?i:\\b(?:TODO|FIXME)\\b)"
inspect:
  - diff
tags:
  - code-comments
---
`TODO` and `FIXME` comments MUST state the specific defect or deferred work clearly enough to be acted upon without external tribal knowledge.

Precedent: Google Style Guides ("TODO Comments").
