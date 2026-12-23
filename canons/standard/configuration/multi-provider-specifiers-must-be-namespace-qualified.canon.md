---
trigger-policy-chain:
  - allow: all
    file-type: programming
inspect:
  - file_text
tags:
  - configuration
  - api-design
---
String specifiers selecting models or backends across multiple providers MUST require an explicit `<provider>:<name>` prefix rather than inferring the provider from bare identifier substrings.

Precedent: RFC 3986 (URI scheme syntax).

Rationale: Prefix heuristics silently misroute requests when local gateways, proxies, or competing vendors serve identically named models.
