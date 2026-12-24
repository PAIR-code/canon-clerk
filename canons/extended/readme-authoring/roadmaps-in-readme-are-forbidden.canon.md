---
trigger-policy-chain:
  - allow: "README.md"
inspect:
  - file_text
tags:
  - readme-authoring
---
Roadmap sections and future milestone schedules are forbidden in the repository `README.md`.

Precedent: Diátaxis documentation framework.

Rationale: Roadmaps move quickly; committing roadmaps to landing documentation introduces stale promises, creates maintenance churn, and risks presenting unreleased work as current capabilities. Future work is best tracked in project issue trackers, milestones, or boards.

**Remediation:** Remove the roadmap or phase timeline from `README.md` and track planned milestones in project issue trackers, milestones, or boards.
