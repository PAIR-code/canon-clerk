# ADR-0014: Adopt SQLite WAL Mode for Local State Cache

- **Status:** Accepted
- **Date:** 2026-06-18
- **Deciders:** Core Storage Maintainers

## Context

Local developer workspaces frequently invoke concurrent read-only queries while
a background indexing worker writes updated metadata. Under SQLite's default
rollback journal mode, readers blocked writers and triggered `SQLITE_BUSY`
errors during parallel test runs.

## Decision

We will configure all local SQLite state databases with `PRAGMA journal_mode = WAL;`
and `PRAGMA synchronous = NORMAL;` upon connection initialization.

## Consequences

### Positive
- Readers and a single writer now operate concurrently without lock contention.
- Write throughput for small metadata transactions improved by ~3x in local benchmarks.

### Negative
- WAL mode creates sidecar `-wal` and `-shm` files alongside the database file,
  which must be ignored by version control and backup scripts.
- WAL databases cannot be safely opened over network filesystems (NFS/SMB); we
  will detect non-local mounts and emit an actionable diagnostic.
