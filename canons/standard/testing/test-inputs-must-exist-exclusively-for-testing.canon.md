---
trigger-policy-chain:
  - allow: all
    file-type: test-code
inspect:
  - file_text
tags:
  - testing
---
Test inputs consumed by unit and integration tests, including compile-time embedded assets, MUST exist solely to exercise the system under test and serve no runtime, build, documentation, or governance role.

Exception: Repository-conformance tests MAY inspect a live production artifact IFF that artifact itself is the subject under test being verified for structural conformance.

Precedent: Gerard Meszaros (*xUnit Test Patterns*: *Shared Fixture* and *Fresh Fixture*).

Rationale: Dual-purpose inputs couple behavioral verification of the system under test to unrelated repository edits—conflating code defects with content changes, amplifying failure blast radius across test suites, and scaling test latency with repository size.
