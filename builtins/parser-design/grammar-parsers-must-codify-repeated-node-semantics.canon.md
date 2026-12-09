---
trigger-policy-chain:
  - allow: "**/*.{bash,c,cjs,cpp,cs,ex,exs,go,h,hpp,java,js,jsx,kt,lua,mjs,php,py,rb,rs,scala,sh,swift,ts,tsx,zig,zsh}"
inspect:
  - diff
tags:
  - parser-design
---
Grammar productions and AST node builders handling repeatable directives or attributes MUST explicitly codify cardinality and merge semantics.

Precedent: Aho, Lam, Sethi & Ullman (*Compilers*); RFC 1122 (Postel's Robustness Principle).
