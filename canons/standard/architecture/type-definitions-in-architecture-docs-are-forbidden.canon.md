---
trigger-policy-chain:
  - deny: "**/*.canon.md"
  - allow: all
    file-type: prose
    semantic-class: doc:spec
inspect:
  - file_text
tags:
  - architecture
---
Architecture specification documents MUST NOT declare physical data structures, concrete type schemas, or language-specific function signatures.

Exception: Architecture specifications MAY include concrete schema or wire-format examples IFF documenting an external, language-agnostic interchange contract (such as a JSON/YAML config schema, HTTP payload, or CLI flag interface).

Precedent: C4 Model (Brown); arc42 architectural documentation standards.
