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
Precedent: NO_COLOR standard (no-color.org).

Rationale: Users and tooling set `NO_COLOR` to suppress ANSI color styling even inside interactive terminals for accessibility, readability, and plain-text capture.

**Remediation:** Check whether the `NO_COLOR` environment variable is set and non-empty before emitting ANSI color escape sequences, disabling color styling when present.
