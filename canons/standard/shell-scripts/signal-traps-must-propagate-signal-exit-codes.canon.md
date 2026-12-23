---
trigger-policy-chain:
  - allow: all
    file-type: shell
    match-str: "trap"
inspect:
  - file_text
tags:
  - shell-scripts
---
Shell `INT` and `TERM` trap handlers MUST terminate with standard `128 + N` signal exit codes (`130` for `INT`, `143` for `TERM`) rather than exiting zero or masking interruption status.

Precedent: POSIX.1-2017 Signal Handling (IEEE Std 1003.1 §2.4); standard `128 + N` signal exit conventions.

Rationale: A trap handler that performs cleanup without an explicit signal exit code lets interrupted scripts appear to exit normally or fail with an ambiguous status, preventing callers and orchestrators from distinguishing cancellation.

**Remediation:** End signal trap commands with `exit 130` for `INT` and `exit 143` for `TERM` (for example, `trap 'cleanup; exit 130' INT; trap 'cleanup; exit 143' TERM`).
