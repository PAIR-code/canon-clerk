---
trigger-policy-chain:
  - allow: "**/*.canon.md"
inspect:
  - file_text
tags:
  - canon-authoring
---
A `Remediation` directive that merely translates the invariant into an imperative instruction without introducing repair guidance not already inferrable from the invariant is forbidden.

Precedent: Canon Format Specification (§5).

Rationale: Tautological remediation restates compliance without assisting the contributor while inflating prompt context.

**Remediation:** Direct the contributor to specific documentation anchors, CLI commands, templates, or refactoring strategies, or omit the directive if remediation is self-explanatory.
