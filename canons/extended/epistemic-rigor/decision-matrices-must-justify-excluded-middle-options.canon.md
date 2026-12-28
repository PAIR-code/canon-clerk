---
trigger-policy-chain:
  - deny: all
    file-type: canon
  - allow: all
    file-type: prose
    semantic-class: [doc:adr, doc:rfc]
inspect:
  - file_text
tags:
  - epistemic-rigor
---
Decision matrices and trade-off sections in ADRs and RFCs that present two mutually exclusive options as the complete solution space MUST explicitly state why hybrid, staged, or intermediate alternatives are infeasible or out of scope.

Exception: A binary decision framing MAY omit excluded-middle justification IFF the two options are logically complementary or exhaustively dictated by an external hard constraint stated in the document.

Precedent: Informal Logic (False Dichotomy / Excluded Middle Fallacy); Architecture Decision Records (Nygard).

Rationale: Framing a continuous design space as an artificial binary steers reviewers toward a predetermined choice and conceals lower-risk incremental or hybrid architectures.
