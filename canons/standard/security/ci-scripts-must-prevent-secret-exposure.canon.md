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
  - security
  - ci
---
Authentication tokens and secrets handled in CI scripts or workflow steps MUST NOT be exposed to command logs, execution traces, or persistent workspace files.

Precedent: GitHub Actions Security Hardening (Using Secrets); OWASP Secrets Management Cheat Sheet.

Rationale: Enabling shell tracing over secret-bearing scopes, printing secret values, or writing credentials into repository configuration leaks sensitive tokens into public CI logs and uploaded build artifacts.

**Remediation:** Keep command tracing disabled whenever secrets are in scope, avoid printing secret-bearing variables or headers, and pass credentials exclusively through ephemeral process environments or per-command options rather than persisting them to disk.
