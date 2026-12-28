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
Normative specifications for cross-cutting contracts MUST be single-sourced in an authoritative document and delegated via hyperlink from component specifications rather than duplicated inline.

Exception: A component specification MAY include a brief informative mention or component-specific override inline IFF it links to the authoritative document for the normative specification.

Precedent: arc42 §8 (Crosscutting Concepts); ISO/IEC Directives Part 2 (Normative References).

Rationale: Separating normative definitions from informative component references prevents silent specification divergence across sibling documents.
