# Postmortem: 2026-08-14 Public API Latency & 503 Outage

- **Incident ID:** INC-2026-0814
- **Severity:** SEV-1
- **Duration:** 47 minutes (14:12–14:59 UTC)
- **Authors:** Core API On-Call Team

## Impact Summary

Between 14:12 and 14:59 UTC on August 14, 2026, 38% of requests to `/v2/orders`
returned HTTP 503 and P99 latency spiked from 120ms to 11.4s. No customer data
was lost or corrupted.

## Root Cause

A routine index backfill migration acquired an `ACCESS EXCLUSIVE` lock on the
`orders_metadata` table because the `CONCURRENTLY` keyword was omitted in the
generated SQL script. Incoming checkout queries queued behind the lock,
exhausting the PgBouncer connection pool within 90 seconds.

## Timeline (UTC)

- **14:10** — Migration job `20260814_add_orders_idx` started in `us-east-1`.
- **14:12** — PagerDuty fired `ApiErrorBudgetBurnFast`.
- **14:18** — On-call identified blocked queries in `pg_stat_activity`.
- **14:24** — Cancelled the migration PID; connection pools began draining.
- **14:59** — Error rates returned to baseline (<0.05%); incident closed.

## Lessons Learned & Action Items

- **What went well:** Alerting fired within two minutes and read-only endpoints
  remained unaffected.
- **Action items:**
  1. Add a CI lint rule rejecting `CREATE INDEX` without `CONCURRENTLY` (Owner: @db-team, Due: 2026-08-21).
  2. Enforce a 5-second `lock_timeout` on all automated migration runners (Owner: @platform, Due: 2026-08-25).
