---
trigger-policy-chain:
  - deny: all
    file-type: canon
  - allow: all
    file-type: prose
    semantic-class: [doc:spec, doc:rfc, doc:policy]
inspect:
  - file_text
tags:
  - epistemic-rigor
---
One-way conditional implications and preconditions in normative specifications, RFCs, and policies MUST NOT have their converse or inverse treated as established in subsequent prose or invariants.

Exception: Subsequent prose MAY apply the converse or inverse IFF the document explicitly establishes biconditional equivalence between the antecedent and consequent.

Precedent: Propositional Logic (Illicit Conversion; Denying the Antecedent).

Rationale: Silently upgrading a one-way implication into an equivalence introduces unsound security assumptions, over-broad rejections, or missing guard conditions when implementers read the contract literally.
