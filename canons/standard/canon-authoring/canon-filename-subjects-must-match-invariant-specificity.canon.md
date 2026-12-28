---
trigger-policy-chain:
  - allow: all
    file-type: canon
inspect:
  - file_text
tags:
  - canon-authoring
---
A canon filename's subject MUST match the specificity of its invariant's governed construct rather than generalizing to a broader umbrella category.

Rationale: Forward-pass decision models score canon paths, derived IDs, and derived titles alongside body text; over-broad stems induce false-positive screening even when the body invariant is precise.
