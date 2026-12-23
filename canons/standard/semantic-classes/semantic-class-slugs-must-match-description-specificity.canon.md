---
trigger-policy-chain:
  - allow: "**/semantic-classes.yaml"
inspect:
  - file_text
tags:
  - semantic-classes
---
Rationale: Evaluators inject the canonical `<axis>:<slug>` directly into discriminative prompts; an overly broad or mismatched slug biases the model toward false positives even when the description is narrow.

Remediation: Rename the slug or align the description so the identifier itself accurately reflects the intended boundary.
