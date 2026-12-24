---
trigger-policy-chain:
  - allow: all
    file-type: [ci-config, shell]
  - allow: "{.github,.gitlab,.buildkite}/**"
    file-type: programming
  - allow: "**/{scripts,bin,tools,ci,hack}/**"
    file-type: programming
inspect:
  - file_text
tags:
  - repo-governance
  - ci
---
Repository automation scripts and CI workflows MUST execute solely against preinstalled host toolchains and language standard libraries without acquiring or vendoring external runtime dependencies.

Exception: CI workflows MAY install or cache dependencies declared in the project's primary build manifest IF the workflow step executes product builds, tests, or lints against that manifest.

Exception: CI workflows MAY fetch and cache a version-pinned, standalone static binary with no external runtime dependencies IF its download is verified against a pinned cryptographic checksum prior to execution.

Precedent: SLSA Build Track (Hermetic Builds); CIS Software Supply Chain Security Guide.

Rationale: Self-contained automation guarantees zero-install local execution, eliminates CI supply-chain drift, and forces complex parsing or protocol logic to be simplified or promoted to the project's primary codebase.

**Remediation:** Replace third-party script packages with standard-library formats (such as JSON), replace inline workflow scripting actions with standalone repository scripts, or move the capability into the project's compiled tooling.
