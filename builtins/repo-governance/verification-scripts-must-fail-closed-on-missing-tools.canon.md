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
Tool-availability checks guarding linting, validation, or security steps in repository verification scripts MUST fail closed when a required external tool is absent rather than silently skipping the check.

Exception: A verification script MAY skip a missing tool check IFF the caller supplies an explicit opt-out flag or environment variable and the script emits a warning.

Precedent: OWASP Design Principles (Fail Securely); NIST SP 800-160 (Fail-Safe Defaults).

Rationale: Silently skipping missing linters or security scanners locally produces false-green pre-flight runs that only fail later in CI, defeating shift-left verification.

**Remediation:** Exit non-zero with installation instructions when a required verification tool is missing from `PATH`, and reserve silent fallback checks strictly for optional performance accelerators.
