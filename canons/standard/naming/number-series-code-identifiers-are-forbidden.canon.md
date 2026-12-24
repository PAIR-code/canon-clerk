---
trigger-policy-chain:
  - allow: all
    file-type: programming
inspect:
  - file_text
tags:
  - naming
---
Programming identifiers distinguished by arbitrary numeric sequence qualifiers rather than domain role are FORBIDDEN.

Exception: A programming identifier MAY include a numeral IF it denotes an explicit version or revision identifier.

Exception: A programming identifier MAY include a numeral IF it belongs to a domain-defined proper name or an authoritative external standard, protocol, or encoding designation.

Exception: A programming identifier MAY include a numeral IF it denotes a literal mathematical or geometric coordinate component standing in for indexed notation within a mathematical domain.

Precedent: Robert C. Martin, *Clean Code* (Ch. 2, "Make Meaningful Distinctions" — Number-Series Naming); Steve McConnell, *Code Complete* (Ch. 11, "The Power of Variable Names"); Domain-Driven Design *Ubiquitous Language* (Evans).

Rationale: Arbitrary numeric suffixes introduce Connascence of Position, forcing readers and AI coding agents on cold read to trace surrounding definitions to infer each symbol's purpose and obscuring homogeneous instances that belong in a collection.
