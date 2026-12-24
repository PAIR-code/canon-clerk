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
Interactive prompts and terminal control animations in CLI commands MUST be disabled when running in non-interactive or automated environments.

Precedent: NO_COLOR standard (no-color.org); Command Line Interface Guidelines (clig.dev §Interactivity).

Rationale: Interactive prompts hang unattended CI jobs indefinitely, while ANSI escapes and spinners pollute log aggregators with control sequence noise.

**Remediation:** Check terminal TTY status and standard environment variables (`CI`, `NO_COLOR`) before initiating prompts or ANSI rendering, terminating with an actionable non-zero exit code if required parameters are missing in non-interactive mode.
