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
CLI commands that report inspection results, audit verdicts, status summaries, or diagnostic lists MUST support a `--json` flag that outputs valid, unadorned JSON to `stdout`.

Precedent: Command Line Interface Guidelines (clig.dev §Output).

Rationale: Automated CI systems and AI agents require deterministic machine-readable JSON payloads rather than fragile scraping of human-oriented terminal text.
