---
trigger-policy-chain:
  - allow: all
    file-type: go
    match-str: "//"
  - allow: all
    file-type: programming
    match-str: ["///", "//!", "/**", "\"\"\"", "'''"]
inspect:
  - file_text
tags:
  - code-comments
---
Symbol and API doc comments on functions, methods, types, fields, and modules MUST factually match the symbol's actual parameters, return values, error or panic conditions, and side effects.

Precedent: *Design by Contract* (Meyer); *A Philosophy of Software Design* (Ousterhout); Google Style Guides.
