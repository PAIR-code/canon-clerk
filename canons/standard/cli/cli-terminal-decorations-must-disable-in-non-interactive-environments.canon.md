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
CLI terminal decorations MUST be disabled in non-interactive environments and whenever `NO_COLOR` is set.

Precedent: NO_COLOR standard (no-color.org); Command Line Interface Guidelines (clig.dev §Interactivity).

Rationale: Unchecked ANSI color escapes and animated spinners pollute log aggregators and break downstream text pipelines with control-sequence noise.

**Remediation:** Check terminal TTY status, `CI`, and `NO_COLOR` before emitting ANSI color escapes or animated spinners, defaulting to plain text output in non-interactive environments.
