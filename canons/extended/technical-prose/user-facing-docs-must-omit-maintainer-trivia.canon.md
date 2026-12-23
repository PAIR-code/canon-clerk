---
trigger-policy-chain:
  - deny: "**/*.canon.md"
  - deny: all
    file-type: prose
    semantic-class: [audience:ai, doc:spec, doc:adr, doc:rfc, doc:plan, doc:policy]
  - allow: all
    file-type: prose
    semantic-class: audience:human
inspect:
  - file_text
tags:
  - technical-prose
---
User-facing technical documentation MUST omit repository-internal implementation details, change history, and contributor-only tooling that external users cannot invoke or inspect through the product's public interface.

Exception: User-facing documentation MAY reference internal architecture or contributor workflows IFF the document explicitly targets contributors or links out to dedicated contributor documentation.

Precedent: Google Developer Documentation Style Guide (Audience and Tone); Diátaxis Documentation Framework (Audience Alignment).

Rationale: Leaking repository-internal paths, pull-request history, or contributor tooling into end-user prose breaks register and clutters user workflows with details they cannot act on.
