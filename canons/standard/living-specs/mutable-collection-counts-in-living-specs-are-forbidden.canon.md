---
trigger-policy-chain:
  - deny: all
    file-type: canon
  - allow: all
    file-type: prose
    semantic-class: doc:spec
inspect:
  - file_text
tags:
  - living-specs
---
Hardcoded item counts, whether written as numerals or number words, are forbidden when referencing extensible or externally defined collections in living specification documents.

Exception: A living specification MAY state a concrete count IF it expresses a fixed structural or protocol invariant.

Exception: A living specification MAY state a concrete count IF it appears inside an established technical term or proper name.

Exception: A living specification MAY state a concrete count IF it states a concrete numeric threshold or labeled illustrative example.

Precedent: DRY / Single Source of Truth (Hunt & Thomas, *The Pragmatic Programmer*); Connascence of Value (Page-Jones); Shotgun Surgery (Fowler, *Refactoring*).

Rationale: Hardcoding the cardinality of a mutable collection couples prose to its current length, causing silent documentation drift or shotgun edits whenever members are added or removed.
