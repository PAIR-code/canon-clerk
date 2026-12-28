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
Technical prose describing system behavior or user workflows MUST attribute actions to concrete actors with active verbs rather than obscuring agency behind stacked nominalizations.

Exception: Prose MAY use an abstract noun or passive construction IFF the actor is genuinely unknown, irrelevant to the contract, or the noun names an established domain entity.

Precedent: Steven Pinker, *The Sense of Style* (Zombie Nouns & Classic Style); Strunk & White, *The Elements of Style* (Use the Active Voice).

Rationale: Stacked nominalizations hide who or what performs an operation, forcing readers to reconstruct causal responsibility across components or user actions.
