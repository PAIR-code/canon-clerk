---
trigger-policy-chain:
  - deny: all
    file-type: shell
  - allow: all
    file-type: programming
inspect:
  - file_text
tags:
  - cli
---
CLI error messages for user-correctable errors MUST provide actionable remediation instructions—including the exact command, flag, or environment variable required to resolve the defect—rather than printing raw stack traces.

Precedent: Command Line Interface Guidelines (clig.dev §Errors); modern compiler diagnostics (rustc).

Rationale: Actionable remediations resolve user defects instantly, whereas raw stack traces conceal solutions and elevate developer debugging friction.

**Remediation:** Catch known domain and configuration exceptions, presenting a concise description of the failure alongside a copy-pasteable remediation command or configuration example.
