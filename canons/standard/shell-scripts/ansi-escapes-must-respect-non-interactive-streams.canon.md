---
trigger-policy-chain:
  - allow: all
    file-type: shell
    match-regex: '(\\033|\\e|\\x1[bB]|\\u001[bB]|\x1b|\btput\b)'
inspect:
  - file_text
tags:
  - shell-scripts
---
ANSI color and cursor escape sequences emitted by shell scripts MUST be disabled when the target output stream is not a TTY or `NO_COLOR` is set.

Precedent: NO_COLOR standard (no-color.org); POSIX.1-2017 `test -t` TTY detection.

Rationale: Unguarded ANSI escape sequences pollute redirected logs, CI transcripts, and downstream parsers with raw control codes.

**Remediation:** Emit ANSI escape sequences only when `[ -t 1 ]` (or `[ -t 2 ]` for `stderr`) is true and `NO_COLOR` is unset, and pass `--color=never` or plain-output flags to child commands in non-interactive runs.
