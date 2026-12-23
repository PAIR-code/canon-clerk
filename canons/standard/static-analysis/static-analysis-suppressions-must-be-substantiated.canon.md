---
trigger-policy-chain:
  - allow: all
    file-type: programming
    match-str:
      - "#[allow("
      - "#![allow("
      - "#[expect("
      - "#![expect("
      - "eslint-disable"
      - "biome-ignore"
      - "oxlint-disable"
      - "@ts-ignore"
      - "@ts-expect-error"
      - "@ts-nocheck"
      - "noqa"
      - "NOQA"
      - "type: ignore"
      - "pyright: ignore"
      - "pylint: disable"
      - "nosec"
      - "nolint"
      - "NOLINT"
      - "SuppressWarnings"
      - "SuppressMessage"
      - "rubocop:disable"
      - "phpstan-ignore"
      - "shellcheck disable"
      - "pragma: no cover"
      - "nosemgrep"
  - allow: ".github/workflows/*.{yml,yaml}"
    match-str: "zizmor: ignore"
inspect:
  - file_text
tags:
  - static-analysis
  - security
---
Inline static-analysis, linter, and security-scanner suppression directives MUST include a specific justification that is factually substantiated by the surrounding code.

Precedent: OWASP Code Review Guide; static-analysis governance practices.

Rationale: Deterministic linters can verify that a suppression comment exists but cannot verify whether its stated claim holds in the surrounding code; vacuous or inaccurate suppressions silently disable safety and security gates.
