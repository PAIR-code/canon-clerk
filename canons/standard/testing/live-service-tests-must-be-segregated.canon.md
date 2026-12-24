---
trigger-policy-chain:
  - allow: all
    file-type: [test-code, ci-config]
inspect:
  - file_text
tags:
  - testing
  - ci
  - monorepo
---
Non-hermetic integration tests requiring live external services or ambient credentials MUST be segregated into isolated execution tiers outside routine commit-stage verification and default pull request CI gates.

Precedent: Martin Fowler (*Continuous Integration*; *Continuous Delivery* commit stage).

Rationale: Routine verification gates must remain fast, deterministic, and executable offline; coupling pre-commit checks or pull request CI gates to live network endpoints causes false-positive failures on forks lacking secrets and introduces provider rate-limit volatility.
