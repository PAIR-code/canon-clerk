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
Symbol and API doc comments on functions, methods, types, fields, and modules MUST factually match the symbol's actual parameters, return values, error or panic conditions, and side effects.

Precedent: *Design by Contract* (Meyer); *A Philosophy of Software Design* (Ousterhout); Google Style Guides.
