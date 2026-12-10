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
Pull requests modifying the canonical documentation URL or public site link in `README.md` MUST update `repository.homepage` in `.github/settings.json` to match.

Rationale: Stale repository homepage metadata breaks sidebar navigation and diverges from the canonical documentation URL when settings-as-code is not updated alongside `README.md`.
