---
inspect:
  - pr_body
tags:
  - git-workflow
---
Verification summaries or checklists restating automated CI gate results are forbidden in pull request descriptions.

Precedent: *Software Engineering at Google* (Ch. 19); Continuous Integration single-source-of-truth practices.

Rationale: Automated CI status checks are the authoritative verification record; manually copying check results into PR descriptions creates stale noise that drifts after subsequent pushes.
