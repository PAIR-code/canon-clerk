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
Authentication tokens and secrets handled in CI scripts or workflow steps MUST NOT be exposed to command logs, execution traces, or persistent workspace files.

Precedent: GitHub Actions Security Hardening (Using Secrets); OWASP Secrets Management Cheat Sheet.

Rationale: Enabling shell tracing over secret-bearing scopes, printing secret values, or writing credentials into repository configuration leaks sensitive tokens into public CI logs and uploaded build artifacts.

**Remediation:** Keep command tracing disabled whenever secrets are in scope, avoid printing secret-bearing variables or headers, and pass credentials exclusively through ephemeral process environments or per-command options rather than persisting them to disk.
