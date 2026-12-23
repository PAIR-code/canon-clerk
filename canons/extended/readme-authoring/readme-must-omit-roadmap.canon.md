---
trigger-policy-chain:
  - allow: "README.md"
inspect:
  - file_text
tags:
  - readme-authoring
---
The repository `README.md` MUST NOT contain roadmap sections, milestone schedules, or future phase projections.

Precedent: Diátaxis documentation framework.

Rationale: Roadmaps move quickly; committing roadmaps to landing documentation introduces stale promises, creates maintenance churn, and risks presenting unreleased work as current capabilities. Future work is best tracked in project issue trackers, milestones, or boards.

**Remediation:** Remove the roadmap or phase timeline from `README.md` and track planned milestones in project issue trackers, milestones, or boards.
