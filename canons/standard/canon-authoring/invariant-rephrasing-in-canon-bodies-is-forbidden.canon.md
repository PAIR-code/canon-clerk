---
trigger-policy-chain:
  - allow: all
    file-type: canon
tags:
  - canon-authoring
---
Exception: A canon Markdown body MAY restate the invariant established by its filename or heading IFF it introduces qualifying constraints or scope boundaries not expressed in the filename or heading.

Precedent: Canon Format Specification (§4.2.8).

Rationale: Canon Clerk automatically derives the normative invariant from the filename; echoing the title in the body consumes prompt tokens without adding new semantic signal.
