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
Public doc comments for optional or nullable parameters MUST state the runtime behavior when the argument is omitted or absent.

Exception: Optional parameters MAY omit explicit default-behavior documentation IFF the signature declares a self-evident literal default value (such as `retries: usize = 3` or `verbose: bool = false`).

Precedent: Google API Design Guide (AIP-134, AIP-140); *A Philosophy of Software Design* (Ousterhout).
