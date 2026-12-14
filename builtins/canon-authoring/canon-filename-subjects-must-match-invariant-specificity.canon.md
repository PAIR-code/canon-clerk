---
trigger-policy-chain:
  - allow: "**/*.canon.md"
inspect:
  - diff
tags:
  - canon-authoring
---
A canon filename's subject MUST match the specificity of its invariant's governed construct rather than generalizing to a broader umbrella category or redundant directory prefix.

Rationale: Forward-pass decision models score canon paths, derived IDs, and derived titles alongside body text; over-broad stems induce false-positive screening even when the body invariant is precise.

**Remediation:** Rename the canon file so its leading subject carries the same qualifying specificity as the body invariant (e.g., `boolean-cli-flags-must-use-positive-polarity.canon.md` rather than `cli-flags-must-use-positive-polarity.canon.md`).
