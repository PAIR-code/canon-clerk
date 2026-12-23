---
trigger-policy-chain:
  - allow: all
    file-type: shell
    match-regex: '\b(python[0-9.]*|pypy[0-9.]*|node|nodejs|deno|bun|ruby|perl|php|lua[0-9.]*|Rscript)\b'
inspect:
  - file_text
tags:
  - shell-scripts
---
Exception: A shell script MAY invoke single-purpose stream-processing utilities IFF the expression performs bounded text or structured-data filtering rather than executing a general-purpose scripting runtime.

Precedent: POSIX.1-2017 Shell Command Language (IEEE Std 1003.1).

Rationale: Inlined secondary-language snippets bypass language-specific syntax checks, import analyzers, and linters while obscuring quoting and failure semantics.

**Remediation:** Express the logic in native shell commands or standard stream filters (`awk`, `sed`, `jq`), or extract complex logic into a standalone script file in an approved language under the same script directory.
