---
trigger-policy-chain:
  - deny: all
    file-type: canon
  - allow: all
    file-type: prose
    semantic-class: [doc:adr, doc:rfc, doc:policy]
inspect:
  - file_text
tags:
  - epistemic-rigor
---
Stated rationales in ADRs, RFCs, and policies MUST supply an independent premise establishing an underlying mechanism, constraint, trade-off, or external precedent rather than restating the conclusion in different words.

Precedent: Informal Logic (Petitio Principii / Circular Reasoning); Chesterton's Fence.

Rationale: Circular justifications mask unexamined assumptions and prevent future maintainers from determining when the original conditions motivating a decision or policy have changed.
