---
trigger-policy-chain:
  - allow: all
    file-type: shell
    match-str: ["mktemp", "/tmp/", "TMPDIR"]
inspect:
  - diff
tags:
  - shell-scripts
---
Temporary files and directories allocated by shell scripts MUST be cleaned up via `EXIT`, `INT`, and `TERM` trap handlers that terminate with standard signal exit codes (`130` for `INT`, `143` for `TERM`).

Exception: A shell script MAY retain a temporary file after normal completion IFF the file is intentionally persisted as a caller-referenced output artifact whose path is reported on exit, while still trapping interruption signals (`INT`, `TERM`) to remove incomplete scratch files.

Precedent: POSIX.1-2017 Signal Handling (IEEE Std 1003.1 §2.4); standard `128 + N` signal exit conventions.

Rationale: Untrapped temporary files accumulate orphaned scratch state after early failures or user interrupts, while missing signal exit codes mask interrupted runs as normal exits.

**Remediation:** Register cleanup traps immediately after initializing temp-path variables (`trap cleanup EXIT; trap 'cleanup; exit 130' INT; trap 'cleanup; exit 143' TERM`) and clear the tracked variable once a file is intentionally promoted to a persisted output path.
