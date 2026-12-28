---
trigger-policy-chain:
  - deny: all
    file-type: canon
  - deny: all
    file-type: prose
    semantic-class: audience:ai
  - allow: all
    file-type: prose
    semantic-class: audience:human
inspect:
  - file_text
tags:
  - technical-prose
---
Self-referential meta-discourse that narrates what a document or section is about to discuss is forbidden in human-facing technical prose.

Exception: A multi-document landing page or long-form guide MAY include a brief navigational signpost IFF it directs the reader to distinct sibling documents or prerequisite sections rather than summarizing the immediately following paragraph.

Precedent: Steven Pinker, *The Sense of Style* (Classic Style — Avoid Metadiscourse); Strunk & White, *The Elements of Style* (Omit Needless Words).

Rationale: Throat-clearing narration delays substantive information, adds zero technical signal, and trains readers to skim past opening paragraphs.
