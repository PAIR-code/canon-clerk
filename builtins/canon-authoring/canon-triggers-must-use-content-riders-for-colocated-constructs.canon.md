---
trigger-policy-chain:
  - allow: "**/*.canon.md"
inspect:
  - diff
tags:
  - canon-authoring
---
A `trigger-policy-chain` entry for a canon governing a syntactic construct or annotation that co-locates inside general-purpose files MUST pair its selector with a `match-str:` or `match-regex:` content rider.

Exception: A `trigger-policy-chain` entry MAY omit a content rider IFF the governed construct lacks a deterministic syntactic marker such that any content filter would induce false negatives.

Precedent: Canon Format Specification (§4.2.3).

Rationale: Matching every source file unconditionally forces `docket` and `audit` to screen diffs that never contain the governed construct, inflating token cost and noise.

**Remediation:** Pair the entry's path or `file-type:` selector with a linear-time `match-str:` or `match-regex:` rider targeting the construct's canonical tokens (such as `#[cfg(test)]`, `TODO`/`FIXME`, `SAFETY:`/`INVARIANT:`, or linter suppression pragmas).
