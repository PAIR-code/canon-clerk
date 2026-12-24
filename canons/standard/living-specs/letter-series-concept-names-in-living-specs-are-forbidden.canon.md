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
Named branches, tracks, modes, options, or domain concepts in living specifications distinguished by arbitrary alphabetical sequence qualifiers rather than domain role are FORBIDDEN.

Exception: A concept name in a living specification MAY include an alphabetical qualifier IFF it belongs to a domain-defined proper name or an authoritative external standard, protocol, or clause designation.

Precedent: Domain-Driven Design *Ubiquitous Language* (Evans); Connascence of Position (Page-Jones); ISO/IEC Directives Part 2 (Consistent Terminology).

Rationale: Labeling distinct architectural branches or modes with arbitrary letters conveys zero semantic scent on cold read, breaks lexical search across sibling documents, and leaves confusing gaps when intermediate tracks are deprecated or removed.
