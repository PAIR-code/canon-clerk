---
trigger-policy-chain:
  - allow: all
    file-type: programming
inspect:
  - file_text
tags:
  - code-comments
---
Workaround and `HACK` comments MUST identify the upstream defect, platform quirk, or external constraint being worked around and the condition under which the workaround can be removed.

Precedent: Chesterton's Fence; Google Style Guides.
