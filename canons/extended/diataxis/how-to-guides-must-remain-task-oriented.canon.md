---
trigger-policy-chain:
  - deny: "**/*.canon.md"
  - deny: all
    file-type: prose
    semantic-class: audience:ai
  - allow: all
    file-type: prose
    semantic-class: diataxis:how-to
inspect:
  - diff
tags:
  - diataxis
---
How-to guide prose MUST focus strictly on actionable steps for completing a specific practical task rather than embedding conceptual background theory or introductory onboarding.

Exception: A how-to guide MAY include a brief contextual sentence for a non-obvious step IFF deeper background theory is delegated via hyperlink to explanatory or reference documentation.

Precedent: Diátaxis Documentation Framework (Daniele Procida, How-to Guides).

Rationale: Practitioners consulting a how-to guide already know their goal; inline theory and beginner onboarding slow task execution and bury the operational sequence.

Remediation: Extract conceptual background theory or beginner onboarding into smaller, dedicated explanation or tutorial documents matching their Diátaxis quadrant and link to them via hyperlink.
