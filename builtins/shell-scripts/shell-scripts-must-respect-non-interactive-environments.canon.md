---
trigger-policy-chain:
  - allow: all
    file-type: shell
inspect:
  - diff
tags:
  - shell-scripts
---
Shell scripts MUST gate interactive terminal prompts and ANSI color or cursor escape sequences behind non-interactive environment checks so unattended runs never hang or emit raw control codes.

Precedent: NO_COLOR standard (no-color.org); POSIX.1-2017 `test -t` TTY detection.

Rationale: Unconditional interactive prompts hang CI runners and AI agent shells indefinitely, while unguarded ANSI escape sequences pollute redirected logs and machine parsers.

**Remediation:** Require explicit CLI flags or defaults instead of interactive `read` prompts when `! [ -t 0 ]` or `CI` is set, and emit ANSI escape sequences only when `[ -t 1 ]` (or `[ -t 2 ]` for `stderr`) is true and `NO_COLOR` is unset.
