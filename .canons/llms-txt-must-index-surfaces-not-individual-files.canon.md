---
trigger-policy-chain:
  - allow: "llms.txt"
references:
  - "llms.txt"
inspect:
  - file_text
tags:
  - internal
  - repo-governance
---
`llms.txt` MUST index architectural surfaces, subsystems, or directory groups rather than enumerating exhaustive lists of individual files.

Precedent: `llms.txt` Specification (llmstxt.org).

Rationale: AI coding assistants require high-level topographical boundaries to navigate large repositories; itemizing individual files reproduces the file system tree and dilutes model attention across primary entry points.
