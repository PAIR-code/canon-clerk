---
trigger-policy-chain:
  - allow: "**/*.{bash,c,cjs,cpp,cs,ex,exs,go,h,hpp,java,js,jsx,kt,lua,mjs,php,py,rb,rs,scala,sh,swift,ts,tsx,zig,zsh}"
  - allow: all
    match-regex: "^#!/"
inspect:
  - diff
tags:
  - security
---
Source code routines that create or persist file-based credentials to the host filesystem MUST explicitly specify POSIX `0o600` mode (`-rw-------`, readable and writable solely by the owner).

Exception: Operating systems lacking native POSIX permission semantics (such as Windows) MAY omit octal mode enforcement IFF file operations fail safe and preserve platform access control.

Precedent: POSIX.1-2017 security guidelines; CIS Benchmarks.

Rationale: Writing credential files with ambient or default umask permissions risks exposing sensitive secrets to other users and processes on shared hosts.
