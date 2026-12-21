---
trigger-policy-chain:
  - allow: all
    file-type: programming
inspect:
  - diff
tags:
  - prompt-engineering
---
Static binary classification or decision-model prompts MUST NOT query the negation or inverse of a target affirmative classification signal and invert the threshold comparison so that scores below the threshold activate that classification.

Exception: A static binary classification or decision-model prompt MAY query the inverse of a target classification signal with an inverted threshold comparison IFF an adjacent inline comment documents empirical calibration evidence establishing superior score separation over the affirmative phrasing.

Rationale: Inverted-polarity classification prompts force the model to reason over an open-ended negative reference class, compressing probability mass near the decision boundary and introducing polarity inconsistency alongside affirmative sibling axes.

**Remediation:** Rewrite the prompt question to ask affirmatively about the target classification signal, align its threshold comparison to `>=`, and update the corresponding score and threshold field names to reflect the affirmative construct.
