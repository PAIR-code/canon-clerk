---
trigger-policy-chain:
  - allow: all
    file-type: shell
inspect:
  - file_text
tags:
  - shell-scripts
---
Teardown shell scripts that remove multiple resources MUST remain idempotent when re-invoked after a partial failure rather than skipping remaining deletions once earlier state has been removed.

Precedent: Crash-Only Software recovery semantics (Candea & Fox, HotOS IX); Infrastructure-as-Code convergent cleanup principles.

Rationale: When a multi-step teardown fails mid-flight—such as a transient network, SSH, or sandbox error during remote cleanup after local artifacts were already deleted—deriving later step targets exclusively from destroyed local state causes retries to exit zero silently while leaving orphaned downstream resources behind.

**Remediation:** Derive target identifiers for subsequent cleanup steps from explicit caller arguments when local state is already absent, re-apply protected-target guards to fallback identifiers, and check remote or downstream resource presence independently before deleting.
