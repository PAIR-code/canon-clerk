---
trigger-policy-chain:
  - allow: all
    file-type: shell
inspect:
  - diff
tags:
  - shell-scripts
---
Standalone shell script files MUST NOT embed or evaluate inlined programs in secondary language interpreters.

Exception: A shell script MAY invoke single-purpose stream-processing utilities IFF the expression performs bounded text or structured-data filtering rather than executing a general-purpose scripting runtime.

Precedent: POSIX.1-2017 Shell Command Language (IEEE Std 1003.1).

Rationale: Inlined secondary-language snippets bypass language-specific syntax checks, import analyzers, and linters while obscuring quoting and failure semantics.

**Remediation:** Express the logic in native shell commands or standard stream filters (`awk`, `sed`, `jq`), or extract complex logic into a standalone script file in an approved language under the same script directory.
