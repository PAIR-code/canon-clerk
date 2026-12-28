---
trigger-policy-chain:
  - allow: all
    file-type: canon
inspect:
  - file_text
tags:
  - canon-authoring
---
A canon filename's subject MUST retain sufficient domain qualification to remain scope-unambiguous when read in isolation without its enclosing directory path.

Exception: A canon filename MAY omit its enclosing domain qualifier IFF the named construct is already uniquely identifiable across the entire repository without parent-directory context.

Rationale: Derived canon IDs, titles, and flat review shortlists frequently present filename stems detached from their directory hierarchy; stripping domain qualifiers from generic sub-constructs makes scoped rules read as universal mandates on cold read.
