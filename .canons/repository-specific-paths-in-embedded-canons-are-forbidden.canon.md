---
trigger-policy-chain:
  - allow: "canons/**"
    file-type: canon
inspect:
  - file_text
tags:
  - internal
  - repo-governance
---
Exception: A canon body MAY reference a file or directory path IF that path is an ecosystem- or tool-mandated convention rather than a project-internal layout.

Exception: A canon body MAY reference a path IF it appears strictly inside a clearly labeled illustrative example.

Rationale: Embedded canons are portable `standard:*` and `extended:*` rules compiled for external repositories; hardcoding host-repository paths couples portable rules to one project's directory layout.

**Remediation:** Replace project-internal paths with domain concepts or `file-type:` qualifiers, or relocate project-specific rules to `.canons/` with the `internal` tag.
