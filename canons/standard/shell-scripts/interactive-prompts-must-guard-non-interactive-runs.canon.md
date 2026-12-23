---
trigger-policy-chain:
  - allow: all
    file-type: shell
    match-regex: '\b(read|select|gum|fzf|dialog|whiptail)\b'
inspect:
  - file_text
tags:
  - shell-scripts
---
Interactive terminal prompts in shell scripts MUST be gated behind interactive TTY and CI environment checks.

Precedent: POSIX.1-2017 `test -t` TTY detection; Command Line Interface Guidelines (clig.dev §Interactivity).

Rationale: Unattended CI runners, scheduled jobs, and AI agent harnesses frequently allocate pseudo-TTYs or lack an interactive operator, causing unguarded `stdin` prompts to hang execution until timeout.

**Remediation:** Check `[ -t 0 ]` and `CI` before invoking `read` or interactive selectors, and require explicit CLI flags or fail with an actionable non-zero exit code when input is missing in non-interactive mode.
