# Incident Retrospective: 2026-10-03 Background Worker Queue Stall

- **Incident:** INC-2026-1003 (SEV-2)
- **Date:** October 3, 2026
- **Impact:** Webhook deliveries were delayed by up to 2 hours for 14,000 tenants.

## What Happened

Following deployment `v4.18.2`, a poison-pill webhook payload containing an
unpaired UTF-16 surrogate caused worker processes to panic before acknowledging
the message. The broker repeatedly redelivered the same message to every healthy
worker until all concurrency slots were wedged in a crash-restart loop.

## Contributing Factors

1. Dead-letter routing was configured for HTTP 5xx failures but not for
   unhandled worker panics.
2. The canary stage only replayed synthetic ASCII payloads and did not sample
   production traffic encodings.

## Remediation & Follow-Up

We rolled back to `v4.18.1` at 09:40 UTC and manually quarantined the poison
message to the dead-letter topic. Follow-up tasks:
- Catch panics at the job boundary and increment `max_deliveries` before DLQ routing.
- Add fuzzing fixtures with malformed Unicode payloads to the webhook parser suite.
