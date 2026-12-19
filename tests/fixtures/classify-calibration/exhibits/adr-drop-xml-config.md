# ADR-0019: Deprecate Legacy XML Configuration Format

- **Status:** Accepted
- **Date:** 2026-07-22
- **Supersedes:** ADR-0003

## Context

The CLI historically supported both `config.xml` and `config.toml`. Maintaining
dual schema parsers, error diagnostics, and migration tests doubled the surface
area for every new configuration key, while telemetry showed fewer than 2% of
active installations still loaded XML files.

## Decision

We will deprecate `config.xml` immediately with a startup warning and remove XML
parsing support completely in the next major release (`v3.0`). A one-shot
`migrate-config` subcommand will convert existing XML files to TOML.

## Consequences

- Eliminates the `quick-xml` dependency and ~1,400 lines of parser glue.
- Existing enterprise deployments relying on XML templates must run the
  migration helper before upgrading to `v3.0`.
