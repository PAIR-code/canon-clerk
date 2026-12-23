---
trigger-policy-chain:
  - allow: all
    file-type: static-typed
inspect:
  - file_text
tags:
  - api-design
  - typescript
---
An Options type configuring a specific function parameter MUST be declared and exported from that function's module rather than an external types module.

Precedent: Common Closure Principle (Martin).
