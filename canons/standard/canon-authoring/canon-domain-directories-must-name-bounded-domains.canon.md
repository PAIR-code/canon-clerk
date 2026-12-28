---
trigger-policy-chain:
  - allow: all
    file-type: canon
inspect:
  - file_text
tags:
  - canon-authoring
---
Canon domain subdirectories MUST name bounded engineering domains rather than catch-all umbrella categories.

Rationale: AI coding assistants and discriminative screening models inspect canon paths on cold read without loading directory contents; catch-all umbrella directory names dilute domain salience and induce false-positive screening across unrelated changes.

**Remediation:** Rename catch-all directories to the specific technical subsystem, artifact class, or discipline their canons govern, or relocate individual canons into existing bounded domains.
