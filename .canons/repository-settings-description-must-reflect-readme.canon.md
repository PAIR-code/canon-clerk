---
trigger-policy-chain:
  - allow: "README.md"
references:
  - ".github/settings.yml"
inspect:
  - diff
tags:
  - internal
  - repo-governance
---
Pull requests modifying the project purpose, tagline, or core summary in `README.md` MUST update `repository.description` in `.github/settings.yml` to reflect the updated positioning.

Rationale: Divergent GitHub About metadata misleads prospective users when settings-as-code drifts behind `README.md`.
