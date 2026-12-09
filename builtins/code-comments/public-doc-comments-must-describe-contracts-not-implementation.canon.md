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
Public API doc comments MUST describe caller-facing contracts rather than private implementation mechanics.

Exception: Public doc comments MAY mention internal implementation details IFF they constitute part of the caller-observable behavioral, concurrency, or algorithmic complexity contract.

Precedent: John Ousterhout (*A Philosophy of Software Design*, Ch. 13.4); *Design by Contract* (Meyer).
