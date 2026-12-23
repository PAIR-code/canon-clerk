---
trigger-policy-chain:
  - allow: all
    file-type: [ci-config, shell]
  - allow: "{.github,.gitlab,.buildkite}/**"
    file-type: programming
  - allow: "**/{scripts,bin,tools,ci,hack}/**"
    file-type: programming
inspect:
  - file_text
tags:
  - repo-governance
  - ci
---
Repository and CI automation scripts MUST terminate immediately with a non-zero exit status on unhandled command or subprocess failures rather than continuing execution with partial or corrupt state.

Exception: A script MAY suppress immediate exit for a specific command IFF it explicitly inspects that command's exit status and either propagates a non-zero exit status on failure or downgrades the failure only when the caller explicitly opted into degraded or offline execution via a dedicated flag or environment variable.

Precedent: POSIX.1-2017 (`set -e`); Python `subprocess` (`check=True`).

Rationale: Suppressing non-zero exit statuses lets broken automation report false green runs and allows destructive follow-on steps to execute after an earlier failure.

**Remediation:** Enable strict error exit modes at script startup (`set -eu` in POSIX shell or `set -euo pipefail` in bash), pass `check=True` to subprocess invocations, avoid unguarded pipelines that mask upstream exit codes, and gate any offline or degraded fallback behind an explicit CLI flag or environment variable.
