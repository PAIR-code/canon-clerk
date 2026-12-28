---
trigger-policy-chain:
  - deny: all
    file-type: canon
  - allow: all
    file-type: prose
    semantic-class: [doc:adr, doc:rfc, diataxis:explanation]
inspect:
  - file_text
tags:
  - epistemic-rigor
---
Causal claims in architectural decision records, RFCs, and explanatory prose MUST be substantiated by stated ruling-out evidence or deductive proof rather than correlation, temporal sequence, or a consistent symptom.

Exception: Prose MAY state an unverified causal explanation IFF explicitly framed as a working hypothesis, probabilistic inference, or bounded assumption.

Precedent: Formal Logic (Affirming the Consequent; Post Hoc Ergo Propter Hoc); Scientific Epistemology (Abductive vs. Deductive Inference).

Rationale: Treating an abductive diagnosis as a proven root cause misleads subsequent incident responders and locks downstream architecture onto unverified assumptions.
