---
inspect:
  - pr_body
  - diff
tags:
  - git-workflow
---
File-by-file or symbol-by-symbol change inventories that restate the code diff are forbidden in pull request descriptions.

Precedent: *Software Engineering at Google* (Ch. 19, "Small Changes").

Rationale: The diff view already enumerates changed files and symbols; narrating them in the PR description buries intent and rationale under redundant prose.
