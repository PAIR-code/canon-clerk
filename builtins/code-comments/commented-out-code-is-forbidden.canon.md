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
Exception: Commented code snippets MAY appear IFF they are illustrative usage examples embedded inside documentation comments.

Precedent: *Clean Code* (Martin); Google Style Guides.
