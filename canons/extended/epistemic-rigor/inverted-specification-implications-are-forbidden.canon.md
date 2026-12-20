---
trigger-policy-chain:
  - deny: "**/*.canon.md"
  - allow: all
    file-type: prose
    semantic-class: [doc:spec, doc:rfc, doc:policy]
inspect:
  - diff
tags:
  - epistemic-rigor
---
Normative specifications, RFCs, and policies defining a one-way conditional implication or precondition MUST NOT treat its converse or inverse as established in subsequent prose or invariants.

Exception: Subsequent prose MAY apply the converse or inverse IFF the document explicitly establishes biconditional equivalence between the antecedent and consequent.

Precedent: Propositional Logic (Illicit Conversion; Denying the Antecedent).

Rationale: Silently upgrading a one-way implication into an equivalence introduces unsound security assumptions, over-broad rejections, or missing guard conditions when implementers read the contract literally.
