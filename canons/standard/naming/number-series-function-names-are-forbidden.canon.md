---
trigger-policy-chain:
  - allow: all
    file-type: programming
    match-regex: "[A-Za-z_][A-Za-z0-9_]*[0-9]"
inspect:
  - file_text
tags:
  - naming
---
Function and method names distinguished by arbitrary numeric sequence qualifiers rather than domain role are FORBIDDEN.

Exception: A function or method name MAY include a numeral IF it denotes an explicit version or revision identifier.

Exception: A function or method name MAY include a numeral IF it belongs to a domain-defined proper name or an authoritative external standard, protocol, or encoding designation.

Exception: A function or method name MAY include a numeral IF the declaration exists exclusively within test code.

Precedent: Robert C. Martin, *Clean Code* (Ch. 2, "Make Meaningful Distinctions" — Number-Series Naming); Steve McConnell, *Code Complete* (Ch. 11, "The Power of Variable Names"); Domain-Driven Design *Ubiquitous Language* (Evans).

Rationale: Arbitrary numeric suffixes on functions and methods introduce Connascence of Position across call sites, forcing readers and AI coding agents on cold read to inspect implementations to distinguish behavioral roles.
