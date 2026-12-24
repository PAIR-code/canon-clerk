---
trigger-policy-chain:
  - allow: all
    file-type: programming
inspect:
  - file_text
tags:
  - naming
---
Programming identifiers distinguished by arbitrary alphabetical sequence qualifiers rather than domain role are FORBIDDEN.

Exception: A programming identifier MAY include a single-letter or alphabetical qualifier IF it belongs to a domain-defined proper name or an authoritative external standard, protocol, or classification scheme.

Exception: A programming identifier MAY consist of a single letter IF it denotes a formal mathematical, algebraic, or generic type metavariable within a mathematical or generic programming context.

Precedent: Robert C. Martin, *Clean Code* (Ch. 2, "Make Meaningful Distinctions"); Steve McConnell, *Code Complete* (Ch. 11, "The Power of Variable Names"); Domain-Driven Design *Ubiquitous Language* (Evans).

Rationale: Arbitrary alphabetical suffixes introduce Connascence of Position without conveying behavioral intent, forcing readers and AI coding agents on cold read to memorize positional mappings across codebases.
