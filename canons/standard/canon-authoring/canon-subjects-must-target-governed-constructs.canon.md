---
trigger-policy-chain:
  - allow: all
    file-type: canon
inspect:
  - file_text
tags:
  - canon-authoring
---
A canon invariant's grammatical subject, whether stated in the body or derived from the filename or heading when the body omits an invariant clause, MUST name the specific domain construct or modification action it governs rather than an enclosing container or umbrella category.

Rationale: During heuristic relevance screening, evaluator models determine jurisdiction from the invariant's grammatical subject; framing a construct-specific rule around its enclosing container or an umbrella noun induces false-positive applicability and boundary flips whenever unrelated changes touch the same container.

**Remediation:** Rewrite the opening subject clause to name the exact construct or change operation under governance: invert container-first prohibitions from `<container> MUST omit <anti-pattern>` to `<anti-pattern> in <container> are forbidden` (with filename `<anti-pattern>-in-<container>-{is,are}-forbidden.canon.md`), or narrow umbrella subjects from `CLI commands that accept file operands...` to `When introducing or modifying a CLI file-input operand...`.
