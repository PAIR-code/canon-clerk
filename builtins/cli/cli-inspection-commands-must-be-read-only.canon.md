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
CLI query, inspection, and diagnostic commands MUST remain strictly read-only, preserving the working tree without mutating files, touching timestamps, or creating untracked cache directories.

Precedent: POSIX query idempotency; static-analysis linter purity standards.

Rationale: Mutating state during read-only inspection dirties working trees and invalidates build caches.
