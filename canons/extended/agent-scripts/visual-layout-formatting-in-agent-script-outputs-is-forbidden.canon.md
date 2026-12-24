---
trigger-policy-chain:
  - deny: "**/*.md"
  - allow: ".agents/skills/**"
tags:
  - agent-scripts
---
Rationale: Whitespace padding, section banners, and punctuation divider rules consume excessive LLM context tokens on syntactic noise without improving model comprehension.

**Remediation:** Emit unpadded delimiter-separated values, JSON, or unadorned key-value lines instead of `column -t` or ASCII dividers.
