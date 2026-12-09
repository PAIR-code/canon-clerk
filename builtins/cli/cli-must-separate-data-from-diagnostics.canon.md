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
CLI commands MUST direct operational diagnostic logging, progress indicators, spinners, warnings, and error messages to `stderr`, reserving `stdout` exclusively for requested command output.

Exception: Multi-format CLI commands MAY render human-readable summary reports and provenance headers to `stdout` IFF the caller selected a human-facing display format while machine-consumable modes (such as `--json` or delimiter-separated output) emit pure payload data on `stdout`.

Precedent: Unix Rule of Composition (McIlroy); Command Line Interface Guidelines (clig.dev).
