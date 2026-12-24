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
Precedent: Command Line Interface Guidelines (clig.dev §Interactivity).

Rationale: Unchecked ANSI escape codes and animated spinners pollute log aggregators and break downstream text pipelines with control-sequence noise.

**Remediation:** Check terminal TTY status and `CI` before emitting ANSI escape codes or animated spinners, defaulting to plain text output in non-interactive environments.
