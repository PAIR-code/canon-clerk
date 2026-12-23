---
trigger-policy-chain:
  - allow: all
    file-type: shell
inspect:
  - file_text
tags:
  - shell-scripts
---
When introducing or modifying state-mutating commands or prerequisite checks in a shell script, all required precondition validations MUST execute before the first state-mutating command.

Exception: A shell script MAY defer a precondition check IF the checked resource is created by an earlier setup step in the same invocation.

Exception: A shell script MAY omit a precondition check IF the caller passes an explicit opt-in flag that bypasses the corresponding downstream action.

Precedent: Google SRE operational automation pre-flight checks; Command Line Interface Guidelines.

Rationale: Mutating local state before verifying downstream prerequisites leaves the workspace partially altered when a later check fails, forcing manual recovery or repeated runs.

**Remediation:** Move prerequisite validation—required binaries, target resolution, safety guards, and remote reachability queries—ahead of the first mutating command so failures exit non-zero without altering state.
