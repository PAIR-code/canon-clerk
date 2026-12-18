---
trigger-policy-chain:
  - allow: all
    file-type: programming
  - allow: "openspec/**"
exists:
  - "openspec/**"
inspect:
  - diff
  - pr_title
  - commit_messages
tags:
  - openspec
  - conventional-commits
---
Pull requests introducing new user-facing functionality (`feat`) MUST add or update living specifications in `openspec/specs/`.

Precedent: OpenSpec; Conventional Commits 1.0.0 (SemVer MINOR); Living Documentation (Martraire).

Rationale: Every user-facing feature expands the system's public contract; shipping functionality without landing corresponding specifications causes immediate specification rot and degrades AI coding agent navigation models.

**Remediation:** Include the corresponding specification changes under `openspec/specs/<capability>/spec.md` (promoted from an OpenSpec change proposal) declaring the requirements and scenarios introduced by this feature.
