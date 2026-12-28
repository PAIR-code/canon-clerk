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
Named domain concepts in living specifications distinguished by arbitrary numeric sequence qualifiers rather than domain role are FORBIDDEN.

Exception: A concept name in a living specification MAY include a numeral IF it denotes an explicit version or revision identifier.

Exception: A concept name in a living specification MAY include a numeral IF it belongs to a domain-defined proper name or an authoritative external standard, protocol, or clause designation.

Precedent: Domain-Driven Design *Ubiquitous Language* (Evans); Connascence of Position (Page-Jones); ISO/IEC Directives Part 2 (Consistent Terminology).
