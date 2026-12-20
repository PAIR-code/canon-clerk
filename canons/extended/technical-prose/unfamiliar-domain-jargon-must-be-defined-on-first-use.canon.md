---
trigger-policy-chain:
  - deny: "**/*.canon.md"
  - deny: all
    file-type: prose
    semantic-class: [audience:ai, diataxis:reference, doc:spec, doc:adr, doc:rfc]
  - allow: all
    file-type: prose
    semantic-class: [diataxis:tutorial, diataxis:how-to, diataxis:explanation, doc:index]
inspect:
  - diff
tags:
  - technical-prose
---
Non-standard domain terminology, project-specific acronyms, and internal codenames in reader-facing prose MUST be defined inline on first introduction within the document.

Exception: Prose MAY omit an inline definition IFF the term's first mention hyperlinks to an authoritative definition or glossary, OR the term is standard general-audience computing terminology.

Precedent: Steven Pinker, *The Sense of Style* (The Curse of Knowledge); Google Developer Documentation Style Guide (Abbreviations and Terminology).

Rationale: Assuming insider familiarity with project-local jargon forces newcomers to decode undefined terms from context and breaks comprehension at the point of entry.
