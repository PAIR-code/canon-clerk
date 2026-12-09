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
Public doc comments for functions returning nullable or optional values MUST state what an absent result signifies.

Exception: Lookup or query functions MAY omit absence-meaning documentation IFF the function name and return type unambiguously establish that absence means no matching element exists.

Precedent: *A Philosophy of Software Design* (Ousterhout, Ch. 13); Google API Design Guide.
