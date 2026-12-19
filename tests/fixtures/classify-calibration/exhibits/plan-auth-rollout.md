# Rollout Plan: OAuth 2.0 PKCE Enforcement for CLI Logins

- **Lead:** Identity Engineering
- **Status:** In Progress

## Goal

Transition all interactive CLI authentication flows from implicit client secrets
to Proof Key for Code Exchange (PKCE) by the end of next month.

## Task Breakdown

1. **Week 1 — Server Support:**
   - Enable `code_challenge` and `code_challenge_method=S256` validation on `/oauth/token`.
   - Emit telemetry metric `auth.cli.pkce_adoption_ratio` broken down by client version.
2. **Week 2 — CLI Release (`v2.9`):**
   - Ship PKCE-by-default login flow in `cli-auth` crate.
   - Display a deprecation banner for clients on `< v2.9`.
3. **Week 3 — Soft Enforcement:**
   - Notify remaining legacy-client org admins via automated email digest.
4. **Week 4 — Hard Cutoff:**
   - Flip `require_pkce_for_cli=true` in production config and revoke legacy static client secrets.

## Risks & Contingency

- Older CI runners pinned to `v2.8` may fail login; maintain a 14-day allowlist
  override key while teams upgrade.
