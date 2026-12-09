---
trigger-policy-chain:
  - allow: "**/*.canon.md"
tags:
  - canon-authoring
---
A canon Markdown body MUST NOT repeat or paraphrase the invariant established by its filename or heading unless introducing qualifying constraints.

Precedent: Canon Format Specification (§4.2.8).

Rationale: Canon Clerk automatically derives the normative invariant from the filename; echoing the title in the body consumes prompt tokens without adding new semantic signal.
