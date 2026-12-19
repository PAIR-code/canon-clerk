# Implementation Plan: Storage Engine v2 Migration

- **Owner:** Storage Platform Team
- **Target Window:** Sprint 42–44 (6 weeks)
- **Tracking Epic:** #1420

## Objective

Migrate all tenant state buckets from the legacy JSON-blob store (`v1`) to the
indexed columnar store (`v2`) with zero scheduled downtime.

## Phase 1: Dual-Write Shadowing (Weeks 1–2)

- [ ] Deploy the `DualWriteAdapter` behind feature flag `storage_v2_shadow`.
- [ ] Enable shadow writes for 10% of staging tenants and compare read parity
      metrics in Grafana.
- [ ] Resolve any schema serialization mismatches before promoting to 100% shadow.

## Phase 2: Backfill & Verification (Weeks 3–4)

- [ ] Run the idempotent backfill worker (`scripts/backfill-v2.sh`) across
      historical partitions in 50k-row batches.
- [ ] Execute checksum verification comparing `v1` and `v2` row digests; require
      zero divergence before cutover.

## Phase 3: Read Cutover & Decommission (Weeks 5–6)

- [ ] Flip primary reads to `v2` in canary (`us-west-2`), then production.
- [ ] Keep `v1` write-shadowing active for 7 days as a fast fallback.
- [ ] Decommission `v1` tables and remove legacy adapter code in Sprint 45.
