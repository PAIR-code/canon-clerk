---
trigger-policy-chain:
  - allow: all
    file-type: canon
inspect:
  - file_text
tags:
  - canon-authoring
---
A canon's `trigger-policy-chain` MUST match all file types, naming conventions, and directory layouts implied by its normative scope rather than silently excluding governed ecosystems.

Exception: A canon's `trigger-policy-chain` MAY restrict matching to a conventional directory path IF the governed tool or specification mandates that path.

Exception: A canon's `trigger-policy-chain` MAY deny a specific `file-type:` qualifier IF a dedicated sibling canon domain governs that file type.

Precedent: Canon Format Specification (§4.2.3).

Rationale: Deterministic pre-filtering in `discover` drops unmatched files before any semantic stage can inspect them, making under-scoped triggers unrecoverable downstream.

**Remediation:** Prefer `file-type:` qualifiers (such as `programming`, `static-typed`, or `shell`) over hand-rolled multi-extension globs or repository layout paths like `**/src/**`, and include ecosystem-specific test or source conventions (such as Rust `#[cfg(test)]` and `**/tests/**` for language-agnostic testing rules).
