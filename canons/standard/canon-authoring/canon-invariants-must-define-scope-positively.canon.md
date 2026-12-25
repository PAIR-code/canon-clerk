---
trigger-policy-chain:
  - allow: all
    file-type: canon
inspect:
  - file_text
tags:
  - canon-authoring
---
Canon invariants, whether stated in the body or derived from the filename or heading when the body omits an invariant clause, MUST demarcate applicability positively by naming the governed construct and precondition, rather than enumerating orthogonal constructs via negative parentheticals (`excluding ...`) inside the invariant clause.

Rationale: In autoregressive relevance screening, listing orthogonal constructs inside an invariant seeds lexical token overlap with unrelated prompts and diffs (keyword priming), pulling orthogonal canons toward the decision boundary and inducing run-to-run flips.

**Remediation:** Move genuine carve-outs for cases falling inside the governed construct's scope into a formal `Exception` directive (`MAY ... IFF ...` for a single exception; `MAY ... IF ...` across multiple), and rely on positive subject specificity to exclude orthogonal constructs.
