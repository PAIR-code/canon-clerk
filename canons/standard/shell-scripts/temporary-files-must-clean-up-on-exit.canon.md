---
trigger-policy-chain:
  - allow: all
    file-type: shell
    match-str: ["mktemp", "/tmp/", "TMPDIR"]
inspect:
  - file_text
tags:
  - shell-scripts
---
Temporary files and directories allocated by shell scripts MUST be removed on normal exit and termination signals via `EXIT`, `INT`, and `TERM` trap handlers.

Exception: A shell script MAY retain a temporary file after normal completion IFF the file is intentionally persisted as a caller-referenced output artifact whose path is reported on exit, while still trapping interruption signals (`INT`, `TERM`) to remove incomplete scratch files.

Precedent: POSIX.1-2017 Signal Handling (IEEE Std 1003.1 §2.4, `trap`).

Rationale: In POSIX `sh` implementations, an `EXIT` trap alone does not reliably execute on fatal `INT` or `TERM` signals unless those signals are trapped explicitly, risking sensitive scratch-data exposure in shared `/tmp` and inode exhaustion on persistent CI runners.

**Remediation:** Register cleanup traps immediately after initializing temp-path variables (`trap cleanup EXIT; trap 'cleanup; exit 130' INT; trap 'cleanup; exit 143' TERM`) and clear the tracked variable once a file is intentionally promoted to a persisted output path.
