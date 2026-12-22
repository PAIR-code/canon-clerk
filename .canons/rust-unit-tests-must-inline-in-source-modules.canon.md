---
trigger-policy-chain:
  - allow: all
    file-type: rust
inspect:
  - diff
tags:
  - internal
  - testing
---
Rust unit tests MUST be declared inline in a trailing `#[cfg(test)] mod tests` block within the source module they test rather than split into separate `tests.rs` or `*_tests.rs` sibling files.

Precedent: *The Rust Programming Language* (Ch. 11.3, "Test Organization").

Rationale: Inlining unit tests at the bottom of the source module keeps behavioral contracts immediately visible alongside the implementation and aligns with the repository's production-only file-size check, which excludes lines below `#[cfg(test)]`.

Remediation: Inline the contents of `tests.rs` or `*_tests.rs` into a trailing `#[cfg(test)] mod tests { ... }` block at the bottom of the corresponding source file and remove the separate sibling test file.
