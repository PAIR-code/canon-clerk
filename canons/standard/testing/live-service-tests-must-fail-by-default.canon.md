---
trigger-policy-chain:
  - allow: "**/*integration*.*"
  - allow: "**/*integration*/**"
  - allow: "**/*.integration.test.*"
  - allow: "**/*.integration.spec.*"
  - allow: "**/*_integration_test.*"
  - allow: "**/test_*integration*.py"
  - allow: "**/*live*.*"
  - allow: "**/*live*/**"
  - allow: "**/tests/**"
  - allow: "**/*.rs"
    match-str: ["#[ignore]"]
inspect:
  - file_text
tags:
  - testing
  - ci
---
Live service integration tests MUST fail by default when required external credentials or endpoints are absent, rather than silently skipping.

Exception: Tests MAY skip execution cleanly IFF an explicit bypass mechanism (such as an opt-out environment variable or runner filter flag) is enabled.

Precedent: Google Testing Blog ("Silent Failures and Anti-Patterns").

Rationale: Silently skipping unconfigured tests creates false confidence in continuous integration environments by passing green when functionality was never exercised; failing by default ensures missing prerequisites are detected immediately.
