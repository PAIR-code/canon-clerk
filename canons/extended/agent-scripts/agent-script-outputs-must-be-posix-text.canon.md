---
trigger-policy-chain:
  - deny: "**/*.md"
  - allow: ".agents/skills/**"
tags:
  - agent-scripts
---
Agent skill scripts MUST emit standard POSIX text streams, consisting exclusively of printable characters and standard newline terminators (`\n`), free from ANSI terminal escapes (`\x1b[...m`), carriage returns (`\r`), or progress spinners.

Precedent: POSIX.1-2017 (IEEE Std 1003.1, Text File); Command Line Interface Guidelines (clig.dev).

Rationale: Terminal escape sequences, animated spinners, and carriage returns consume model tokens, corrupt automated parsers, and crash non-interactive subshell harnesses.
