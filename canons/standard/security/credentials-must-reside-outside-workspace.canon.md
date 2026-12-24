---
tags:
  - security
---
Plaintext credentials MUST NOT be written to or stored within the repository workspace directory tree, even when excluded from version control via `.gitignore`.

Precedent: OWASP Secrets Management Cheat Sheet.

Rationale: Tool-using AI coding agents operate within the workspace with arbitrary file-reading capabilities; keeping plaintext credentials inside the repository root risks unintentional exfiltration or exposure in tool traces and model contexts.

**Remediation:** Source secrets from host process environment variables or user-level configuration directories outside the repository workspace.
