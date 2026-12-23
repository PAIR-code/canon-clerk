---
trigger-policy-chain:
  - allow: all
    file-type: programming
    match-regex: "(?i)\\b(TODO|FIXME)\\b"
inspect:
  - file_text
tags:
  - code-comments
---
`TODO` and `FIXME` comments MUST state the specific defect or deferred work clearly enough to be acted upon without external tribal knowledge.

Precedent: Google Style Guides ("TODO Comments").
