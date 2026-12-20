---
inspect:
  - pr_body
  - diff
tags:
  - epistemic-rigor
---
Causal root-cause claims in pull request descriptions MUST be substantiated by stated ruling-out evidence, reproduction proof, or code-level causal mechanism rather than correlation, temporal sequence, or a consistent symptom.

Exception: A pull request description MAY state an unverified causal explanation IFF explicitly framed as a working hypothesis, probabilistic inference, or bounded assumption.

Precedent: Formal Logic (Affirming the Consequent; Post Hoc Ergo Propter Hoc); Scientific Epistemology (Abductive vs. Deductive Inference).

Rationale: Pull request descriptions serve as the permanent forensic record for defect fixes; overstated root-cause claims obscure recurring defects and misdirect future debugging when symptoms reappear.
