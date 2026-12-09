---
trigger-policy-chain:
  - allow: "**/*.canon.md"
inspect:
  - diff
tags:
  - canon-authoring
---
A canon's `trigger-policy-chain` MUST match all file types, naming conventions, and directory layouts implied by its normative scope rather than silently excluding governed ecosystems.

Exception: A canon's `trigger-policy-chain` MAY restrict matching to a conventional directory path IFF the governed tool or specification mandates that path (such as `.github/workflows/**` or `.agents/skills/**`).

Precedent: Canon Format Specification (§4.2.3).

Rationale: Under-scoped globs or hardcoded layout assumptions create silent enforcement blind spots whenever governed code resides outside the assumed extension set or directory tree.

**Remediation:** Prefer `file-type:` qualifiers (such as `programming`, `static-typed`, or `shell`) over hand-rolled multi-extension globs or repository layout paths like `**/src/**`, and include ecosystem-specific test or source conventions (such as Rust `#[cfg(test)]` and `**/tests/**` for language-agnostic testing rules).
