---
trigger-policy-chain:
  - allow: "**/*.{bash,c,cjs,cpp,cs,ex,exs,go,h,hpp,java,js,jsx,kt,lua,mjs,php,py,rb,rs,scala,sh,swift,ts,tsx,zig,zsh}"
  - allow: all
    match-regex: "^#!/"
inspect:
  - diff
tags:
  - code-comments
---
Code comments MUST describe the current code and its invariants rather than narrating diffs, edits, or historical changes.

Precedent: Google Style Guides; Git version-control hygiene.
