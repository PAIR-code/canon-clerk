---
trigger-policy-chain:
  - deny: all
    file-type: canon
  - deny: all
    file-type: prose
    semantic-class: [audience:ai, doc:spec]
  - allow: all
    file-type: prose
    semantic-class: diataxis:reference
inspect:
  - file_text
tags:
  - diataxis
---
Technical reference documentation MUST present factual, neutral descriptions of system interfaces and behavior rather than embedding instructional walkthroughs or opinionated commentary.

Exception: A reference entry MAY include a minimal self-contained usage snippet IFF it illustrates the documented interface's syntax or contract without narrating a multi-step tutorial.

Precedent: Diátaxis Documentation Framework (Daniele Procida, Reference).

Rationale: Readers consult reference material for fast, unambiguous lookup; narrative tutorials and editorial commentary dilute scanability and obscure exact behavioral facts.

Remediation: Extract instructional walkthroughs or opinionated commentary into dedicated tutorial, how-to guide, or explanation documents and link to them.
