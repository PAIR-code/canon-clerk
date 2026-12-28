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
  - architecture
---
Exception: Architecture specifications MAY include concrete schema or wire-format examples IFF documenting an external, language-agnostic interchange contract.

Precedent: C4 Model (Brown); arc42 architectural documentation standards.

Rationale: Architecture documents capture conceptual boundaries and contracts rather than physical data structures or language-specific signatures; duplicating concrete source types in prose causes rapid drift against the codebase.
