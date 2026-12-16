---
trigger-policy-chain:
  - allow: all
    file-type: test-code
inspect:
  - diff
tags:
  - testing
  - code-quality
---
Tests that create temporary files or directories on the host filesystem MUST allocate them through a managed temporary-storage helper that guarantees unique path isolation with automatic cleanup on exit or panic, rather than constructing raw temporary paths with manual removal.

Precedent: *Software Engineering at Google* (Ch. 13, "Test Flakiness"); Gerard Meszaros (*xUnit Test Patterns*, "Erratic Test", "Shared Fixture").

Rationale: Hand-rolled temporary paths risk cross-test collisions under parallel execution and leak leftover files or directories onto the host filesystem whenever an assertion panics before manual cleanup executes.
