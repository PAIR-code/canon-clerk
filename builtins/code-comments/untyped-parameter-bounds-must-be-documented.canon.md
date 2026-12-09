---
trigger-policy-chain:
  - allow: "**/*.{bash,c,cjs,cpp,cs,ex,exs,h,hpp,java,js,jsx,kt,lua,mjs,php,py,rb,rs,scala,sh,swift,ts,tsx,zig,zsh}"
    match-str: ["///", "//!", "/**", "\"\"\"", "'''"]
  - allow: "**/*.go"
    match-str: "//"
inspect:
  - diff
tags:
  - code-comments
---
Runtime numeric or domain range bounds enforced on a primitive parameter outside its static type MUST be documented in the function's public doc comment.

Precedent: *Design by Contract* (Meyer); *Code Complete* (McConnell); Google Style Guides.
