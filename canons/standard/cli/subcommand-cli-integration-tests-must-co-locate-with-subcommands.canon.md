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
  - file_text
tags:
  - testing
  - cli
---
Subcommand-specific CLI integration tests MUST co-locate directly alongside their respective subcommand definition modules, reserving the root CLI integration test suite exclusively for global entrypoint dispatch, top-level flag routing, and process termination signals.

Precedent: *Software Engineering at Google* (Ch. 11, "Testing Overview"); Go and Rust test layouts.

Rationale: Co-locating integration tests with their target subcommand subsystem enforces spatial locality, prevents monolithic test bottleneck files, and enables targeted, low-latency test execution during focused development.

**Remediation:** Parameterize subcommand execution handlers over injectable I/O stream handles (`stdin`, `stdout`, `stderr`) so co-located test suites can exercise argument parsing and command execution in-memory without spawning child OS processes.
