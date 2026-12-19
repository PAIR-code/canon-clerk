# RFC-0042: Multiplexed Streaming Transport for Batch Inference

- **Status:** Draft (Open for Comment)
- **Author:** Transport Working Group
- **Created:** 2026-09-12

## Summary

We propose replacing the current per-batch HTTP/1.1 request/response loop with
a multiplexed HTTP/2 streaming transport to reduce tail latency during high-fanout
evaluation stages.

## Motivation

Under concurrent workloads (>8 in-flight batches), head-of-line blocking and
repeated TLS session negotiations contribute 18–24% of P99 stage latency. A
persistent bidirectional stream allows incremental token accounting and early
cancellation when an upstream short-circuit fires.

## Proposed Design

1. Introduce a `StreamTransport` trait behind the existing `ProviderTransport` port.
2. Encode each batch as a length-delimited JSON frame with an explicit `batch_id`
   correlation header.
3. Preserve idempotent retry semantics by replaying only unacknowledged frames on
   `GOAWAY` or `RST_STREAM`.

## Alternatives Considered

- **Option A: Increase HTTP/1.1 connection pool size.** Rejected because it
  scales file descriptors linearly with concurrency and still suffers from
  slow-start congestion windows on cold pools.
- **Option B: Adopt gRPC with generated protobuf stubs.** Rejected to avoid
  adding a `protoc` build-time dependency for downstream packagers.

## Trade-Offs & Open Questions

- Streaming complicates deterministic VCR-style HTTP cassette recording in tests.
- Should frame-level timeouts inherit the per-request ceiling or introduce a
  separate idle-frame watchdog? Reviewers are invited to weigh in before
  final comment period closes on 2026-10-01.
