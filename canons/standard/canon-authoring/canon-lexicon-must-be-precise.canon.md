---
trigger-policy-chain:
  - allow: all
    file-type: canon
inspect:
  - file_text
tags:
  - canon-authoring
---
Canons MUST employ precise domain, architectural, and systems terminology where established concepts exist, avoiding colloquial or imprecise approximations.

Rationale: High-specificity terminology anchors the model's latent representation to unambiguous engineering concepts, eliminating edge-case drift without verbose qualifying prose.

**Remediation:** Replace loose colloquial approximations (such as "clean", "simple", or "move") with standard systems and domain terminology (such as "POSIX-compliant", "shunt", "idempotent", or "monotonic").
