---
trigger-policy-chain:
  - deny: "**/*.canon.md"
  - allow: all
    file-type: prose
    semantic-class: doc:spec
inspect:
  - file_text
tags:
  - living-specs
---
Named phases, stages, operations, or domain concepts in living specifications distinguished by arbitrary numeric sequence qualifiers rather than domain role are FORBIDDEN.

Exception: A concept name in a living specification MAY include a numeral IF it denotes an explicit version or revision identifier.

Exception: A concept name in a living specification MAY include a numeral IF it belongs to a domain-defined proper name or an authoritative external standard, protocol, or clause designation.

Precedent: Domain-Driven Design *Ubiquitous Language* (Evans); Connascence of Position (Page-Jones); ISO/IEC Directives Part 2 (Consistent Terminology).

Rationale: Naming distinct architectural stages or concepts by arbitrary ordinal numbers breaks conceptual traceability across sibling specifications, forcing human reviewers and AI coding agents on cold read to reconstruct positional mappings and causing brittle renumbering when stages are inserted or removed.
