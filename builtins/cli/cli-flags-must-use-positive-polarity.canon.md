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
Boolean CLI flags MUST be declared with positive polarity, providing a `--no-<flag>` prefix for negation rather than introducing inherently negative flag names.

Precedent: Command Line Interface Guidelines (clig.dev §Arguments and flags); GNU option conventions.

Rationale: Inherently negative flags create confusing double-negatives when passed boolean arguments in scripts or configuration files (e.g. `--no-validation=false`).
