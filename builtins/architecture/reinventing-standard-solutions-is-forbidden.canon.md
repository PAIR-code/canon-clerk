---
trigger-policy-chain:
  - allow: "**"
tags:
  - architecture
  - code-quality
---
Exception: A bespoke solution MAY be introduced IFF existing industry solutions cannot satisfy documented architectural requirements, security constraints, or verifiable performance benchmarks.

Precedent: The Pragmatic Programmer (DRY).

Rationale: Bespoke reimplementations of vetted platform or standard-library capabilities increase maintenance burden and introduce avoidable edge-case defects.
