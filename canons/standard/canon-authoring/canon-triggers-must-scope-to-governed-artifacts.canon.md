---
trigger-policy-chain:
  - allow: all
    file-type: canon
inspect:
  - file_text
tags:
  - canon-authoring
---
A canon's `trigger-policy-chain` for an invariant governing a specific class of files, languages, or artifacts MUST be declared to restrict evaluation strictly to targets within that class.

Exception: `trigger-policy-chain` MAY be omitted IF the invariant applies unconditionally across every file type in the repository.

Exception: `trigger-policy-chain` MAY be omitted IF the canon's `inspect` planes evaluate strictly non-file exhibits (`pr_title`, `pr_body`, `commit_messages`, or `linked_issues`).

Precedent: Canon Format Specification (§4.2.3).

Rationale: Unscoped or overly broad triggers admit unrelated diffs into `docket` and `audit`, wasting evaluation tokens and inducing false-positive relevance flips.
