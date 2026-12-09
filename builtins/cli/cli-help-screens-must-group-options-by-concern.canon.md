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
CLI `--help` screens exposing multiple distinct configuration concerns MUST organize flags into categorized sections rather than displaying a flat list.

Precedent: GNU Coding Standards §4.8; modern CLI help conventions (cargo, kubectl).

Rationale: Option grouping provides progressive disclosure, preventing advanced flags from obscuring primary workflow options.
