---
trigger-policy-chain:
  - allow: all
    file-type: test-code
inspect:
  - file_text
tags:
  - testing
---
Unit tests MUST NOT assert exact equality against incidental release metadata that changes across routine releases.

Exception: Backward-compatibility regression suites MAY assert against frozen historical release identifiers IFF verifying wire-format compatibility against archived legacy fixtures.

Precedent: *Software Engineering at Google* (Ch. 12, "Unit Testing").

Rationale: Hardcoding incidental release metadata detects no behavioral regressions while guaranteeing synthetic CI failures during routine release bumps.

**Remediation:** Replace literal metadata assertions with structural format assertions or relational checks against the source manifest.
