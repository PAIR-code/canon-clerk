---
trigger-policy-chain:
  - deny: "**/*.canon.md"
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
Human-facing technical prose MUST state facts, rationale, and instructions directly rather than padding sections with self-referential meta-discourse that narrates what the document or section is about to discuss.

Exception: A multi-document landing page or long-form guide MAY include a brief navigational signpost IFF it directs the reader to distinct sibling documents or prerequisite sections rather than summarizing the immediately following paragraph.

Precedent: Steven Pinker, *The Sense of Style* (Classic Style — Avoid Metadiscourse); Strunk & White, *The Elements of Style* (Omit Needless Words).

Rationale: Throat-clearing narration delays substantive information, adds zero technical signal, and trains readers to skim past opening paragraphs.
