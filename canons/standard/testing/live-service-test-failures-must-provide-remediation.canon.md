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
---
When live service integration tests fail due to missing ambient credentials or unreachable endpoints, failure diagnostics MUST output actionable remediation instructions.

Precedent: Command Line Interface Guidelines (clig.dev §Errors).

Rationale: Providing specific recovery steps (such as configuration file paths, sample snippets, environment variable names, or key generation URLs) eliminates triage guesswork and accelerates developer onboarding.
