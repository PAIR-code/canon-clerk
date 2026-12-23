---
trigger-policy-chain:
  - allow: all
    file-type: test-code
inspect:
  - file_text
tags:
  - testing
---
Test assertions on concurrently populated collections MUST NOT rely on positional indexing or arrival order.

Exception: A test assertion on a concurrently populated collection MAY index by position or assert sequence order IFF the test or system under test deterministically orders the collection before the assertion executes or explicitly constrains its cardinality to a single element.

Precedent: *Software Engineering at Google* (Ch. 13, "Test Flakiness"); Martin Fowler (*Eradicating Non-Determinism in Tests*).

Rationale: Thread and task scheduling varies across CPU counts and runner load, so concurrent producers acquire locks or push to shared buffers in nondeterministic order, causing intermittent CI failures when assertions assume a fixed arrival sequence.

**Remediation:** Normalize captured records by sorting on a deterministic key or collecting into a set or map keyed by stable item identity before asserting, or replace positional indexing with existential or universal predicates over the collection.
