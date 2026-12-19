# RFC-0051: WebAssembly Sandbox for Custom Policy Evaluators

- **Status:** Under Review
- **Proposer:** Security & Runtime SIG
- **Target Milestone:** Q1 2027

## Problem Statement

Today, custom policy checks require either declarative YAML globs or shelling
out to host binaries. Allowing arbitrary host binaries breaks hermetic CI
guarantees and exposes credentials on the runner.

## Proposal

Embed a WASI Preview 2 runtime (`wasmtime`) with fuel-metered execution and
zero ambient filesystem or network capabilities. Policy modules receive a
read-only serialized exhibit buffer and return a bounded boolean/score verdict.

## Design Sketch

```wit
interface policy-evaluator {
    evaluate: func(path: string, content: list<u8>) -> result<bool, string>;
}
```

Execution fuel is capped per exhibit to guarantee termination in linear time.

## Alternatives Considered

- **Embedded Lua / Starlark interpreter:** Lower binary size (~400 KiB vs ~6 MiB),
  but forces authors to learn a single scripting dialect rather than compiling
  from Rust, Go, or TypeScript.
- **Containerized sidecars:** Unacceptable startup latency on macOS and Windows
  developer workstations.

## Unresolved Questions

- How should module digests be pinned in lockfiles to prevent supply-chain drift?
- What is the acceptable binary-size budget increase for the release artifact?
