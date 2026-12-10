---
trigger-policy-chain:
  - allow: ".github/workflows/**"
  - allow: ".github/actions/**"
  - allow: ".gitlab-ci.yml"
  - allow: ".circleci/**"
  - allow: "azure-pipelines.yml"
  - allow: "Jenkinsfile"
  - allow: "{.github,.gitlab,.buildkite}/**"
    file-type: programming
  - allow: "**/{scripts,bin,tools,ci,hack}/**"
    file-type: programming
  - allow: all
    file-type: shell
inspect:
  - diff
tags:
  - repo-governance
  - ci
---
Repository and CI automation scripts MUST terminate immediately on unhandled command or subprocess failures rather than continuing execution with partial or corrupt state.

Exception: A script MAY suppress immediate exit for a specific command IFF it explicitly inspects and handles that command's exit status.

Precedent: POSIX.1-2017 (`set -e`); Python `subprocess` (`check=True`).

Rationale: Swallowing non-zero exit statuses lets broken CI checks report false green builds and allows destructive follow-on steps to run after an earlier failure.

**Remediation:** Enable strict error exit modes at script startup (such as `set -eu` in POSIX shell or `set -euo pipefail` in bash) and pass `check=True` to subprocess invocations unless the return code is explicitly branched on.
