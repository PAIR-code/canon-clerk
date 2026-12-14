---
trigger-policy-chain:
  - deny: "**/*.md"
  - allow: ".agents/skills/**"
tags:
  - agent-scripts
---
Agent skill scripts MUST serve as lightweight plumbing conduits that directly stream underlying tool outputs to stdout/stderr, and MUST NOT synthesize custom reporting dashboards or re-format standard tool output.

Exception: Scripts MAY redirect unmodified tool output to a temporary file IFF required to enforce output-size shunting bounds AND the script avoids re-formatting or summarizing it: failing or final steps emit either the unmodified output or a raw tail with the temporary file path, while passing intermediate steps in multi-step scripts MAY emit only the temporary file path (or a short raw tail with the path) so they do not crowd out subsequent steps.

Rationale: AI coding assistants read standard CLI output natively; re-parsing tool outputs into bespoke dashboards adds latency, creates maintenance overhead, and corrodes agent confidence in the output, whereas keeping passing intermediate shunted steps compact preserves stdout budget for final verdicts in multi-step scripts.
