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
Boolean CLI flags MUST use positive polarity names.

Exception: A boolean CLI flag MAY use a `--no-<flag>` prefix IFF it negates an existing positive-polarity flag.

Precedent: Command Line Interface Guidelines (clig.dev §Arguments and flags); GNU option conventions.

Rationale: Inherently negative flags create confusing double-negatives when passed boolean arguments in scripts or configuration files (e.g. `--no-validation=false`).
