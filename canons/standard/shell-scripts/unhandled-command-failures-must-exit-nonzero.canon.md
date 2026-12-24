---
trigger-policy-chain:
  - allow: all
    file-type: shell
inspect:
  - file_text
tags:
  - shell-scripts
---
Unhandled command and pipeline failures in shell scripts MUST terminate execution immediately with a non-zero exit status rather than continuing or masking upstream exit codes.

Exception: A shell script MAY suppress immediate exit for a specific command IF it explicitly captures that command's exit status and propagates a non-zero exit status on failure.

Exception: A shell script MAY suppress immediate exit for a specific command IF it explicitly captures that command's exit status and degrades only under an explicit caller opt-in flag or environment variable.

Precedent: POSIX.1-2017 Shell Command Language (`set -e`); Bash Strict Mode (`set -euo pipefail`).

Rationale: Ignoring failed commands or letting unguarded pipelines mask upstream non-zero exit statuses produces false-green runs and lets subsequent steps operate on partial or corrupt state.

**Remediation:** Enable strict error exit modes at script startup (`set -eu` in POSIX `sh` or `set -euo pipefail` in `bash`), avoid unguarded pipelines that hide producer failures, and capture expected non-zero statuses via explicit conditional branches (`if ! cmd; then rc=$?; ...`) rather than bare `|| true`.
