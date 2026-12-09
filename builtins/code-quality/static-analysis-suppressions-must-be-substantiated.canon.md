---
trigger-policy-chain:
  - allow: "**/*.{bash,c,cjs,cpp,cs,ex,exs,go,h,hpp,java,js,jsx,kt,lua,mjs,php,py,rb,rs,scala,sh,swift,ts,tsx,zig,zsh}"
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
  - allow: all
    match-regex: "(?s)^#!/.*shellcheck\\s+disable"
inspect:
  - diff
tags:
  - code-quality
  - security
---
Inline static-analysis, linter, and security-scanner suppression directives MUST include a specific justification that is factually substantiated by the surrounding code.

Precedent: OWASP Code Review Guide; static-analysis governance practices.

Rationale: Deterministic linters can verify that a suppression comment exists but cannot verify whether its stated claim holds in the surrounding code; vacuous or inaccurate suppressions silently disable safety and security gates.
