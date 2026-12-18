# Embedded Canon Corpus (`canons/`)

This directory contains the reusable, domain-scoped rule packs compiled directly into the `canon-clerk` binary, along with the shared embedded base `file-type:` catalog (`file-types.yaml`).

- **[`standard/`](standard/):** Default-on baseline rule packs (`standard:<domain>/<slug>`), enabled automatically unless excluded via `--no-standard-canons` or `.canons/policy-chains.yaml`.
- **[`extended/`](extended/):** Opt-in specialized or opinionated rule packs (`extended:<domain>/<slug>`), disabled by default and enabled explicitly via `.canons/policy-chains.yaml` or `--canon`.
- **[`file-types.yaml`](file-types.yaml):** Immutable embedded base `file-type:` vocabulary shared by `standard:*`, `extended:*`, and downstream `.canons/` rules.

For the full domain index, see the root [`README.md`](../README.md#the-canon-corpus). Looking for repository-local (`internal`) dogfood canons specific to `canon-clerk` itself? See [`.canons/`](../.canons/).

## Conventions

- All canon files MUST reside under `standard/<domain>/*.canon.md` or `extended/<domain>/*.canon.md`, carry their `<domain>` tag, and omit the `internal` tag.
- Domain names MUST be strictly disjoint between `standard/` and `extended/`.
- Every embedded canon MUST enforce a portable, reusable standard free of repository-specific paths or tooling assumptions.
