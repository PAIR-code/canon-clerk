---
trigger-policy-chain:
  - allow: "**/*.{bash,c,cjs,cpp,cs,ex,exs,go,h,hpp,java,js,jsx,kt,lua,mjs,php,py,rb,rs,scala,sh,swift,ts,tsx,zig,zsh}"
inspect:
  - diff
tags:
  - configuration
  - api-design
---
String specifiers selecting models or backends across multiple providers MUST require an explicit `<provider>:<name>` prefix rather than inferring the provider from bare identifier substrings.

Precedent: RFC 3986 (URI scheme syntax).

Rationale: Prefix heuristics silently misroute requests when local gateways, proxies, or competing vendors serve identically named models.
