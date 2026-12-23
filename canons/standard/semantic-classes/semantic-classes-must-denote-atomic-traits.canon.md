---
trigger-policy-chain:
  - allow: "**/semantic-classes.yaml"
inspect:
  - file_text
tags:
  - semantic-classes
---
Each entry in `semantic-classes.yaml` MUST denote a single orthogonal document trait rather than bundling independent axes into a compound class.

Rationale: Independent atomic classes remain composable via ordered `trigger-policy-chain:` rules and avoid combinatorial catalog sprawl or ambiguous partial matches.

Remediation: Split compound classes into separate orthogonal `<axis>:<slug>` entries (for example, `audience:novice` and `diataxis:tutorial` rather than `doc:novice-tutorial`).
