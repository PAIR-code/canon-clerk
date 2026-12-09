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
CLI error messages for user-correctable errors MUST provide actionable remediation instructions—including the exact command, flag, or environment variable required to resolve the defect—rather than printing raw stack traces.

Precedent: Command Line Interface Guidelines (clig.dev §Errors); modern compiler diagnostics (rustc).

Rationale: Actionable remediations resolve user defects instantly, whereas raw stack traces conceal solutions and elevate developer debugging friction.

**Remediation:** Catch known domain and configuration exceptions, presenting a concise description of the failure alongside a copy-pasteable remediation command or configuration example.
