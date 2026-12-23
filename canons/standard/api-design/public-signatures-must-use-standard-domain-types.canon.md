---
trigger-policy-chain:
  - allow: all
    file-type: static-typed
inspect:
  - file_text
tags:
  - api-design
---
Public function signatures MUST use standard-library domain types rather than raw primitives when the target language's standard library provides the domain type.

Exception: Public function signatures MAY use a dedicated custom or third-party domain type instead of a standard-library domain type IF that type enforces equivalent or stricter domain invariants.

Exception: Public function signatures MAY use UTF-8 string primitives for platform-independent normalized POSIX path keys IF the standard library provides only an OS-native path type whose platform-dependent separators or non-UTF-8 encoding violate the signature's cross-platform contract.

Exception: Wire-protocol, FFI, or CLI serialization boundary types MAY use raw primitives IF the external schema or ABI requires primitive representations.

Precedent: "Parse, Don't Validate" (King); Martin Fowler (*Refactoring*, Primitive Obsession).
