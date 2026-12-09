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
Public doc comments for functions returning ordered or sortable collections MUST state whether element ordering is guaranteed and by what criterion when callers depend on order.

Exception: Functions returning inherently unordered sets or maps MAY omit ordering documentation IFF the return type itself conveys unordered iteration semantics.

Precedent: *A Philosophy of Software Design* (Ousterhout, Ch. 13); Google API Design Guide.
