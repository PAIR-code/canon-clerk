---
trigger-policy-chain:
  - allow: "**/semantic-classes.yaml"
inspect:
  - file_text
tags:
  - semantic-classes
---
Semantic classes MUST classify whole-document semantic properties; traits reliably detectable via file paths, extensions, shebangs, or regular expressions are forbidden.

Rationale: Deterministic file-type catalogs and content riders execute locally at zero model cost; discriminative model evaluation is reserved for semantic document properties.

Remediation: Move path- or syntax-detectable traits into `file-types.yaml` or deterministic `trigger-policy-chain:` modifiers (`file-type:`, `match-shebang:`, `match-str:`, or `match-regex:`).
