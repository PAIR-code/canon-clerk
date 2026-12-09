---
trigger-policy-chain:
  - allow: "**/*.{bash,c,cjs,cpp,cs,ex,exs,go,h,hpp,java,js,jsx,kt,lua,mjs,php,py,rb,rs,scala,sh,swift,ts,tsx,zig,zsh}"
inspect:
  - diff
tags:
  - configuration
  - api-design
---
Persistent configuration file formats MUST organize settings into orthogonal, typed namespaces separating upstream provider settings from shared defaults and execution target overrides, rather than employing flat root keys.

Precedent: Docker `config.json`; AWS CLI profiles; Kubernetes `kubeconfig`.

Rationale: Isolating provider definitions from target overrides prevents key collisions and supports extensible vendor settings without bespoke key prefixes.
