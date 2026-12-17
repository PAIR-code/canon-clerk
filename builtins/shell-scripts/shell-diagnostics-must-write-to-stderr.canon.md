---
trigger-policy-chain:
  - allow: all
    file-type: shell
inspect:
  - diff
tags:
  - shell-scripts
---
Operational diagnostics, progress messages, warnings, and errors emitted by shell scripts MUST be directed to `stderr` rather than `stdout`.

Exception: A shell script MAY print human-readable status summaries to `stdout` IFF the script is a top-level verification or orchestration entrypoint whose primary output is a human-facing run report rather than composable stream data.

Precedent: Unix Rule of Composition (McIlroy); POSIX.1-2017 Standard Streams (`stdout`/`stderr`).

Rationale: Mixing warnings, trace lines, or truncation notices into `stdout` corrupts downstream pipelines, command substitutions, and machine-parsed tool outputs.

**Remediation:** Redirect diagnostic `echo` and `printf` calls to `stderr` (`>&2`), reserving `stdout` exclusively for primary payload data.
