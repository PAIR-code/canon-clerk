---
trigger-policy-chain:
  - allow: all
    file-type: canon
inspect:
  - file_text
tags:
  - canon-authoring
---
A `trigger-policy-chain` entry for a canon governing a sub-file syntactic construct or annotation that co-locates inside general-purpose files MUST pair its selector with a `match-str:` or `match-regex:` content rider.

Exception: A `trigger-policy-chain` entry MAY omit a content rider IF `file-type:` classification already isolates the governed construct.

Exception: A `trigger-policy-chain` entry MAY omit a content rider IF the governed construct lacks a deterministic syntactic marker such that any content filter would induce false negatives.

Precedent: Canon Format Specification (§4.2.3).

Rationale: Matching every source file unconditionally forces `docket` and `audit` to screen diffs that never contain the governed construct, inflating token cost and noise.
