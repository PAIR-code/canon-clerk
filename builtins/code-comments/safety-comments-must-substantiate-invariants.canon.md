---
trigger-policy-chain:
  - allow: "**/*.{bash,c,cjs,cpp,cs,ex,exs,go,h,hpp,java,js,jsx,kt,lua,mjs,php,py,rb,rs,scala,sh,swift,ts,tsx,zig,zsh}"
    match-regex:
      - "(?i)\\b(SAFETY|INVARIANT)\\b"
      - "\\bunsafe\\b"
inspect:
  - diff
tags:
  - code-comments
---
`SAFETY:`, `INVARIANT:`, and concurrency or locking justification comments MUST explain why the required precondition holds given the surrounding code, rather than merely asserting safety or restating the operation.

Precedent: The Rustonomicon; Rust standard library safety comment guidelines.
