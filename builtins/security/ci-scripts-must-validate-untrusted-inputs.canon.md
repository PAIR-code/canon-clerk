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
  - security
  - ci
---
Untrusted external inputs consumed by CI scripts or workflow steps MUST be validated against an explicit allowlist before interpolation into filesystem paths, version-control references, or shell commands.

Precedent: GitHub Actions Security Hardening (Untrusted Input); OWASP Input Validation Cheat Sheet.

Rationale: Pull request metadata, branch names, and downloaded workflow artifacts are attacker-controllable; interpolating them unvalidated enables command injection, path traversal, and arbitrary ref manipulation.

**Remediation:** Validate external values against a strict character or format allowlist (such as a positive integer regex for PR numbers) and pass values as quoted arguments or environment variables rather than interpolated command strings.
