---
trigger-policy-chain:
  - allow: all
    file-type: shell
inspect:
  - diff
tags:
  - shell-scripts
---
Shell scripts MUST direct operational diagnostics, progress messages, warnings, and errors to `stderr`, reserving `stdout` exclusively for requested command output.

Exception: A shell script MAY print human-readable status summaries to `stdout` IFF the script is a top-level verification or orchestration entrypoint whose primary output is a human-facing run report rather than composable stream data.

Precedent: Unix Rule of Composition (McIlroy); POSIX.1-2017 Standard Streams (`stdout`/`stderr`).

Rationale: Mixing warnings, trace lines, or truncation notices into `stdout` corrupts downstream pipelines, command substitutions, and machine-parsed tool outputs.

**Remediation:** Redirect diagnostic `echo` and `printf` calls to `stderr` (`>&2`), and emit only primary payload data on `stdout`.
