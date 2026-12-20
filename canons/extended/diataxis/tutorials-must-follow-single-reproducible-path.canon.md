---
trigger-policy-chain:
  - deny: "**/*.canon.md"
  - deny: all
    file-type: prose
    semantic-class: audience:ai
  - allow: all
    file-type: prose
    semantic-class: diataxis:tutorial
inspect:
  - diff
tags:
  - diataxis
---
Tutorial prose MUST guide the learner along a single reproducible sequence of steps to a concrete outcome rather than branching into alternative workflows or extended conceptual digressions.

Exception: A tutorial MAY include a brief inline clarification or prerequisite note IFF it links out to dedicated explanatory or reference documentation for deeper treatment.

Precedent: Diátaxis Documentation Framework (Daniele Procida, Tutorials).

Rationale: Choice points and background theory interrupt a newcomer's hands-on momentum and turn a reliable first-run learning exercise into an error-prone decision tree.

Remediation: Extract alternative workflows, extended conceptual digressions, or detailed option tables into smaller, dedicated how-to guide, explanation, or reference documents matching their Diátaxis quadrant and link to them via hyperlink.
