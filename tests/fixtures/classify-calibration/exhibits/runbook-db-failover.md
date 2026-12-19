# Runbook: PostgreSQL Primary Failover (us-east-1)

- **Owner:** Database Reliability Engineering (on-call: `#db-oncall`)
- **Severity:** SEV-1 / SEV-2
- **Alert Trigger:** `PostgresPrimaryUnreachable` for > 2 minutes

## Pre-Flight Verification

Before promoting a replica, confirm the primary is genuinely unreachable and not
experiencing a transient Prometheus scrape blip:

1. Check primary liveness from the bastion host:
   ```bash
   pg_isready -h pg-primary-01.internal -p 5432 -t 5
   ```
2. Verify replication lag on `pg-replica-02.internal` is under 5 seconds:
   ```sql
   SELECT now() - pg_last_xact_replay_timestamp() AS replay_lag;
   ```
3. Announce failover start in `#incident-bridge` and pause automated deploys.

## Execution Steps

1. Fence the failed primary to prevent split-brain writes:
   ```bash
   fleetctl isolate --node pg-primary-01.internal --reason "SEV1-failover"
   ```
2. Promote `pg-replica-02.internal` to primary:
   ```bash
   ssh pg-replica-02.internal "sudo -u postgres pg_ctl promote -D /var/lib/postgresql/16/main"
   ```
3. Update the PgBouncer writer VIP and reload connection pools:
   ```bash
   consul kv put db/primary/host pg-replica-02.internal
   fleetctl reload pgbouncer-us-east-1
   ```

## Post-Failover Verification

- Confirm write probes return HTTP 200 on `/healthz/db` within 30 seconds.
- Verify `pg_is_in_recovery()` returns `f` on the new primary.

## Rollback Procedure

Do **not** re-attach the old primary directly as writer. If promotion fails,
escalate immediately to the secondary DBRE on-call and restore from the latest
WAL-G base backup into a fresh standby node.
