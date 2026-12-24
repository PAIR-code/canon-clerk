---
trigger-policy-chain:
  - allow: all
    file-type: programming
inspect:
  - file_text
tags:
  - api-design
---
Intermediate stages of an execution pipeline MUST NOT be exposed as public domain exports.

Exception: An intermediate pipeline stage MAY be exposed as a public export IF it has distinct, documented external consumers beyond the pipeline orchestrator.

Exception: A low-level utility package MAY export an atomic operation IF that primitive is documented and tested as a standalone public utility independent of any enclosing pipeline orchestrator.

Precedent: Domain-Driven Design (Evans); YAGNI ("You Aren't Gonna Need It").

Rationale: Exporting unconsumed intermediate pipeline stages bloats public API surface area, encourages redundant caller loops, and prematurely freezes internal implementation details.
