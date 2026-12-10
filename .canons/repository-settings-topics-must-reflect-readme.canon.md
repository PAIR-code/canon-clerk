---
trigger-policy-chain:
  - allow: "README.md"
references:
  - ".github/settings.json"
inspect:
  - diff
tags:
  - internal
  - repo-governance
---
Pull requests introducing, removing, or renaming core capabilities, tools, or architectural domains in `README.md` MUST update `repository.topics` in `.github/settings.json` to reflect the active taxonomy.

Rationale: Outdated repository topics degrade GitHub search discoverability and misrepresent the repository's current capabilities.
