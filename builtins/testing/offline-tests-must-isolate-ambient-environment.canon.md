---
trigger-policy-chain:
  - allow: "**/*.test.*"
  - allow: "**/*.spec.*"
  - allow: "**/*_test.*"
  - allow: "**/test_*.*"
  - allow: "**/*Test.*"
  - allow: "**/*Tests.*"
  - allow: "**/*IT.*"
  - allow: "**/*.bats"
  - allow: "**/tests/**"
  - allow: "**/test/**"
  - allow: "**/__tests__/**"
  - allow: "**/spec/**"
  - allow: "**/*.rs"
    match-str: ["#[cfg(test)]", "#[test]"]
inspect:
  - diff
tags:
  - testing
  - code-quality
---
Offline tests (including unit tests and subprocess or CLI integration tests) exercising environment-sensitive behavior MUST inject an explicit, isolated environment—controlling both process environment variables and host configuration paths (such as `HOME` and `XDG_CONFIG_HOME`)—rather than inheriting ambient host state.

Exception: A test MAY invoke an ambient-environment entrypoint IFF every environment-sensitive option and host configuration path exercised by the test is explicitly overridden on the test input.

Precedent: *Software Engineering at Google* (Ch. 13, "Test Flakiness"); Gerard Meszaros (*xUnit Test Patterns*, "Erratic Test").

Rationale: Inheriting live host variables or workstation configuration files causes tests to diverge between developer machines and continuous integration, either failing when runner-injected flags alter default behavior or accidentally authenticating against live services via ambient credentials.
