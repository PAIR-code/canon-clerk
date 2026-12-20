# Repository-Local Canons (`.canons/`)

This directory holds **repo-local (`internal`) [canons](../SPEC.md)** (declarative Markdown engineering rules dogfooded on the `canon-clerk` repository itself: architecture doc discipline, `llms.txt` hygiene, `SPEC.md` exemplar alignment, GitHub repository metadata parity, and embedded corpus portability).

Looking for the reusable, domain-scoped rule packs embedded into the `canon-clerk` binary (`standard:<domain>/<slug>` and opt-in `extended:<domain>/<slug>`)? See [`canons/`](../canons/) ([`canons/standard/`](../canons/standard/) and [`canons/extended/`](../canons/extended/), indexed in the root [`README.md`](../README.md#the-canon-corpus)).

## Conventions

- All canon files MUST use the `*.canon.md` extension (`SPEC.md` §2.1); non-canon Markdown documents like this `README.md` are ignored by `discover` and `validate`.
- Every canon in `.canons/` MUST remain flat (no subdirectories) and carry the `internal` tag.
- Portable standards applicable to any adopting repository belong in [`canons/standard/<domain>/`](../canons/standard/) or [`canons/extended/<domain>/`](../canons/extended/) instead.
