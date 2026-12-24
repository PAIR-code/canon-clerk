---
trigger-policy-chain:
  - allow: all
    file-type: programming
inspect:
  - file_text
tags:
  - security
---
Routines reading file-based credentials on POSIX platforms MUST verify file permissions and reject files readable by group or world.

Exception: Routines executing on operating systems lacking native POSIX permission semantics MAY bypass octal mode verification IFF file operations fail safe and preserve platform access control.

Precedent: OpenSSH and GnuPG credential permission enforcement.

Rationale: Credential defense-in-depth requires active verification at the consumption boundary; silently reading secrets from world-readable files permits privilege escalation and credential exfiltration on multi-user systems.
