---
trigger-policy-chain:
  - allow: all
    file-type: [programming, data, prose]
  - allow: "**/*.{jinja,j2,hbs,mustache,prompt}"
inspect:
  - file_text
tags:
  - prompt-engineering
---
Static binary classification or decision-model prompts MUST NOT query the negation or inverse of a target affirmative classification signal and invert the threshold comparison so that scores below the threshold activate that classification.

Exception: A static binary classification or decision-model prompt MAY query the inverse of a target classification signal with an inverted threshold comparison IFF an adjacent inline comment documents empirical calibration evidence establishing superior score separation over the affirmative phrasing.

Precedent: Google Gemini Prompt Design Strategies (affirmative instruction framing); OpenAI Prompt Engineering Guide; Psychometric Item-Wording Polarity Calibration (Schriesheim & Hill, 1981).

Rationale: Inverted-polarity classification prompts force the model to reason over an open-ended negative reference class, compressing probability mass near the decision boundary and introducing polarity inconsistency alongside affirmative sibling axes.
