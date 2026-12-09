---
trigger-policy-chain:
  - allow: "**/*.test.*"
  - allow: "**/*.spec.*"
  - allow: "**/*_test.*"
  - allow: "**/test_*.py"
  - allow: "**/tests/**"
  - allow: "**/*.rs"
    match-str: ["#[cfg(test)]", "#[test]"]
inspect:
  - diff
tags:
  - testing
  - code-quality
---
Unit tests exercising environment-sensitive behavior MUST inject an explicit environment rather than inheriting ambient host process environment variables.

Exception: A unit test MAY invoke an ambient-environment entrypoint IFF every environment-sensitive option exercised by the test is explicitly overridden on the test input.

Precedent: *Software Engineering at Google* (Ch. 13, "Test Flakiness"); Gerard Meszaros (*xUnit Test Patterns*, "Erratic Test").

Rationale: Inheriting live host variables causes tests that pass on a developer workstation to fail in continuous integration when runner-injected flags alter default behavior.
