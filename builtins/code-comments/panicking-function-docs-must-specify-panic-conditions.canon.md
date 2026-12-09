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
Public doc comments for functions that can panic, abort, or throw unchecked runtime assertions MUST document the caller-reachable preconditions that trigger termination.

Exception: Functions MAY omit panic documentation IFF termination occurs only on unreachable internal invariant failures or unrecoverable allocator exhaustion.

Precedent: *Design by Contract* (Meyer); *A Philosophy of Software Design* (Ousterhout).
