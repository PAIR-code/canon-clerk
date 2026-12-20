---
trigger-policy-chain:
  - deny: "**/*.canon.md"
  - deny: all
    file-type: prose
    semantic-class: [audience:ai, doc:spec]
  - allow: all
    file-type: prose
    semantic-class: diataxis:reference
inspect:
  - diff
tags:
  - diataxis
---
Technical reference documentation MUST present factual, neutral descriptions of system interfaces and behavior rather than embedding instructional walkthroughs or opinionated commentary.

Exception: A reference entry MAY include a minimal self-contained usage snippet IFF it illustrates the documented interface's syntax or contract without narrating a multi-step tutorial.

Precedent: Diátaxis Documentation Framework (Daniele Procida, Reference).

Rationale: Readers consult reference material for fast, unambiguous lookup; narrative tutorials and editorial commentary dilute scanability and obscure exact behavioral facts.

Remediation: Extract instructional walkthroughs or architectural commentary into smaller, dedicated tutorial, how-to guide, or explanation documents matching their Diátaxis quadrant and link to them via hyperlink.
