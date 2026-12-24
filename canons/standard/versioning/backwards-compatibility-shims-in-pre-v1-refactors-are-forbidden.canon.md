---
inspect:
  - diff
references:
  - "**/Cargo.toml"
  - "**/package.json"
  - "**/pyproject.toml"
tags:
  - versioning
---
Transitional backwards-compatibility shims for renamed or replaced internal domain concepts are forbidden in major-version-zero (`0.y.z`) packages.

Precedent: Semantic Versioning 2.0.0 (Clause 4).

Rationale: Initial development (`0.y.z`) is inherently unstable; preserving compatibility shims for unreleased internal constructs introduces dead code, splits developer lexicon, and complicates architectural maintenance without user benefit.
