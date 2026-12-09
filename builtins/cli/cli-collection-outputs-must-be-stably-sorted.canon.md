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
Precedent: Reproducible Builds (reproducible-builds.org); POSIX collation rules.

Rationale: Deterministic sorting eliminates spurious snapshot diffs, flaky test assertions, and cognitive confusion in automated diff evaluation.

**Remediation:** Apply an explicit natural alphanumeric sort (e.g. sorting by file path, line number, or canonical identifier) to result collections prior to terminal rendering or JSON serialization.
