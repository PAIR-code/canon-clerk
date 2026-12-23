---
trigger-policy-chain:
  - deny: all
    file-type: shell
  - allow: all
    file-type: programming
inspect:
  - file_text
tags:
  - cli
---
CLI flags configuring provider- or service-specific operational options MUST be namespace-qualified with the provider name rather than adopting generic root names.

Precedent: Multi-provider SDK conventions (OpenTelemetry, AWS CLI); Command Line Interface Guidelines (clig.dev §Arguments and flags).

Rationale: Generic names like `--api-key` presume a single vendor, forcing breaking deprecations when additional integrations arrive.
