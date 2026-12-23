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
Doc comments on exported public API functions returning ordered or sortable collections MUST state whether element ordering is guaranteed and by what criterion when callers depend on order.

Exception: Functions returning inherently unordered sets or maps MAY omit ordering documentation IFF the return type itself conveys unordered iteration semantics.

Precedent: *A Philosophy of Software Design* (Ousterhout, Ch. 13); Google API Design Guide.
