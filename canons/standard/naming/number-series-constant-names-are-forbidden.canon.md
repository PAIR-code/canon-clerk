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
Named constant declarations distinguished by arbitrary numeric sequence qualifiers rather than domain role are FORBIDDEN.

Exception: A constant name MAY include a numeral IF it denotes an explicit version or revision identifier.

Exception: A constant name MAY include a numeral IF it belongs to a domain-defined proper name or an authoritative external standard, protocol, or encoding designation.

Exception: A constant name MAY include a numeral IF the declaration exists exclusively within test code.

Precedent: Robert C. Martin, *Clean Code* (Ch. 2, "Make Meaningful Distinctions" — Number-Series Naming); Steve McConnell, *Code Complete* (Ch. 11, "The Power of Variable Names"); Domain-Driven Design *Ubiquitous Language* (Evans).

Rationale: Arbitrary numeric suffixes on constants hide which domain threshold, stage, or configuration each value governs, turning reference sites into opaque positional lookups on cold read.
