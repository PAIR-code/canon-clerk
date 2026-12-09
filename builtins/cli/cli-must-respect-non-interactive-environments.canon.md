---
trigger-policy-chain:
  - allow: "**/*.{bash,c,cjs,cpp,cs,ex,exs,go,h,hpp,java,js,jsx,kt,lua,mjs,php,py,rb,rs,scala,sh,swift,ts,tsx,zig,zsh}"
  - allow: all
    match-regex: "^#!/"
inspect:
  - diff
tags:
  - cli
---
CLI commands MUST detect non-interactive or automated environments (`!isTTY`, `CI=true`, or `NO_COLOR=1`) and automatically disable interactive prompts, ANSI color escapes, and animated terminal spinners.

Precedent: NO_COLOR standard (no-color.org); Command Line Interface Guidelines (clig.dev §Interactivity).

Rationale: Interactive prompts hang unattended CI jobs indefinitely, while ANSI escapes and spinners pollute log aggregators with control sequence noise.

**Remediation:** Check terminal TTY status and standard environment variables (`CI`, `NO_COLOR`) before initiating prompts or ANSI rendering, terminating with an actionable non-zero exit code if required parameters are missing in non-interactive mode.
