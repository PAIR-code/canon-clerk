---
trigger-policy-chain:
  - deny: "**/*.canon.md"
  - deny: all
    file-type: prose
    semantic-class: [audience:ai, doc:spec, doc:plan]
  - allow: all
    file-type: prose
    semantic-class: diataxis:explanation
inspect:
  - diff
tags:
  - diataxis
---
Explanatory documentation MUST focus on conceptual architecture, design rationale, and trade-offs rather than embedding imperative task procedures or exhaustive interface reference tables.

Exception: An explanation document MAY include a brief illustrative command or compact summary table IFF it directly clarifies a conceptual distinction and delegates full procedures or specifications via hyperlink.

Precedent: Diátaxis Documentation Framework (Daniele Procida, Explanation).

Rationale: Embedding step-by-step procedures or full parameter tables inside conceptual prose couples understanding-oriented narrative to volatile operational details and duplicates authoritative guides or references.

Remediation: Extract embedded task procedures or exhaustive interface tables into smaller, dedicated how-to guides or reference documents matching their Diátaxis quadrant and link to them via hyperlink.
