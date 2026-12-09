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
Public doc comments for functions returning raw numeric values representing physical, temporal, or scaled measurements MUST state the unit of measurement.

Exception: Functions returning raw numeric values MAY omit unit documentation IFF the unit is encoded in the function name or the returned value is a dimensionless count or ratio.

Precedent: *A Philosophy of Software Design* (Ousterhout, Ch. 13); Google Style Guides.
