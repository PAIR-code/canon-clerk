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
Interactive CLI prompts MUST be disabled in non-interactive or automated environments.

Precedent: Command Line Interface Guidelines (clig.dev §Interactivity).

Rationale: Interactive stdin prompts hang unattended CI jobs and automated pipelines indefinitely.

**Remediation:** Check terminal TTY status and `CI` before initiating interactive prompts, falling back to defaults or failing fast when required inputs are absent.
