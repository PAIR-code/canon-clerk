---
trigger-policy-chain:
  - allow: "**/semantic-classes.yaml"
inspect:
  - file_text
tags:
  - semantic-classes
---
Semantic-class descriptions MUST employ precise, high-salience domain terminology that distinguishes the class from adjacent catalog entries.

Rationale: Decision models treat specific domain terms as conceptual anchors; vague or colloquial descriptions cause score bleed across neighboring classes.

Remediation: Replace generic phrasing with established taxonomy terms (such as "Diátaxis tutorial" or "Architecture Decision Record") and state explicit boundary exclusions where adjacent classes overlap.
