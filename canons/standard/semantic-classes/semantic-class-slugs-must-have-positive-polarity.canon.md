---
trigger-policy-chain:
  - allow: "**/semantic-classes.yaml"
inspect:
  - file_text
tags:
  - semantic-classes
---
Rationale: Ordered `trigger-policy-chain:` `deny:` and `allow:` entries already express set negation at zero additional model cost; negated slugs duplicate existing concepts and increase cross-slug evaluation overhead.

Remediation: Define only the affirmative class (for example, `genre:fiction` rather than `genre:non-fiction`) and exempt it via a leading `deny:` rule in `trigger-policy-chain:`.
