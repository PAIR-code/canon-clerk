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
Temporary files and directories created by tests MUST be allocated via a managed helper guaranteeing unique path isolation and automatic cleanup on exit or panic, rather than raw temporary paths with manual removal.

Exception: Synthetic path strings passed to in-memory test doubles or parsers MAY use literal temporary paths IFF no host filesystem I/O occurs.

Precedent: *Software Engineering at Google* (Ch. 13, "Test Flakiness"); Gerard Meszaros (*xUnit Test Patterns*, "Erratic Test", "Shared Fixture").

Rationale: Raw temporary paths collide under parallel execution and leak filesystem artifacts when an assertion panics before manual cleanup runs.
