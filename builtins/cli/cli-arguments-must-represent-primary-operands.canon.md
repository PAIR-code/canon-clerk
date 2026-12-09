---
trigger-policy-chain:
  - allow: "**/*.{bash,c,cjs,cpp,cs,ex,exs,go,h,hpp,java,js,jsx,kt,lua,mjs,php,py,rb,rs,scala,sh,swift,ts,tsx,zig,zsh}"
  - allow: all
    match-regex: "^#!/"
inspect:
  - diff
tags:
  - cli
---
Primary operational targets of a CLI command MUST be accepted as positional arguments rather than requiring named flags.

Precedent: POSIX Utility Syntax Guidelines 4 & 5; Command Line Interface Guidelines (clig.dev, "Arguments for what, flags for how").

Rationale: Positional operands optimize shell expansion and eliminate redundant flag boilerplate.
