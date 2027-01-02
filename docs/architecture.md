# Architecture & The Caseload Pipeline

**Status:** Authoritative Architectural Standard  
**Domain Concept:** The Caseload DAG Execution Model

---

## 1. Overview & Motivation

Canon Clerk is an automated review gate that enforces declarative engineering rule packs (*canons*) without incurring the prohibitive latency and cost of evaluating every rule with deep reasoning models on every commit.

Evaluation is orchestrated across a **Directed Acyclic Graph (DAG)** organized around a central, cumulative state container: **The Caseload**.

Rather than disjoint subcommands producing disparate outputs, Canon Clerk treats the entire evaluation as a functional state machine where subcommands serve as named **terminal stop points** along the DAG, typically formulated as crisp, single-word **imperative verbs** (and domain stage nouns where clearer, such as `trial`):

```mermaid
flowchart TD
    intake --> discover --> validate
    configure -.-> probe["probe (diagnostic)"]
    survey["survey (repo context)"]
    census["census (repo inventory)"] --> sample["sample (bounded sample)"]

    validate --> classify["classify (lazy semantic)"]
    configure --> classify
    classify --> docket
    docket --> admit --> dismiss --> vet --> trial --> audit

    intake --> screen["screen (inquiry firewall)"]
    survey --> screen
    configure --> screen
    validate --> apprise["apprise (apprisal)"]
    screen --> apprise
    configure --> apprise
    apprise --> advise["advise (advisory opinion)"]
    survey --> advise
    configure --> advise
```

---

## 2. Architectural Documentation Suite

The complete architectural specification is partitioned across the following dedicated documents:

### Core Framework & Execution Model
- **[Caseload DAG Overview](architecture/overview.md):** The Caseload paradigm, Hexagonal Architecture (Ports & Adapters with the CLI binary as the driving adapter), Feeder Branches $\to$ Adjudication Track & Advisory Track, the Architectural Triad (Colorability $\to$ Admissibility $\to$ Compliance), Token & Latency Sieve funnel, `Caseload` schema, and telemetry event stream.
- **[DAG Scheduling & Semantics](architecture/scheduling.md):** Transitive dependency closure calculation, branch pruning, the Guarded/Lazy Scheduling Invariant (zero-credential short-circuits for un-governed changes), telescoping backfill mode, and the static schedule lookup table.
- **[Provider Profiles, Capabilities & Decision Budgets](architecture/providers.md):** Built-in and custom provider profiles (`google`, `typesafe`, `local`, custom `<slug>`), canonical `<provider>:<model>` grammar, `Discriminator` vs. `Generator` capabilities, `DecisionBudgetProfile` context/batching matrices, per-profile defaults, and shared provider/credential/endpoint/thinking CLI & environment cascades.
- **[Provider Transport & Rate-Limit Scheduling](architecture/transport.md):** Shared pooled HTTPS connection lifecycle on the persistent background reactor, per-origin `429`/`503` cooldown gating with monotonic coalescing and staggered release, multi-source retry-delay precedence, bounded transient retry (`--max-retries`, `--max-backoff-ms`), and single-shot `probe` isolation.
- **[Exhibit Materialization, Overlay & Rendering](architecture/exhibits.md):** Cross-cutting diff head-context budget (`--diff-head-lines`), `--workspace-state head|base` in-memory patch overlays (fail-closed `references:` vs. best-effort diff expansion), unified 1-based line coordinates, pan-source topological span tiling, structural breadcrumb skeletons, per-stage exhibit character ceilings, and filing metadata plane rendering.
- **[Workspace Policy Chains & Evaluation](architecture/policy.md):** Cross-cutting declarative `<scope>/.canons/policy-chains.yaml`, `<scope>/.canons/file-types.yaml`, and `<scope>/.canons/semantic-classes.yaml` discovery, repo-policy vs. clerk-runtime isolation, trusted-checkout boundaries (`--workspace-state base`), fail-fast schema validation (exit code `2`), and nearest-scope-first `allow`/`deny` lexical cascading.
- **[GitHub Platform Adapter, Checks & Comment Publication](architecture/github.md):** Stage-agnostic GitHub REST API adapter for PR/Issue ingestion (`--github-pr`, `--github-issue`), Check Run publication (`--publish-github-check`, 50-annotation `PATCH` batching), and replaceable sticky GitHub Issue advisory comments (`--publish-github-issue-comment`, bounded RFC 8288 marker lookup, job/run provenance footers), target/credential resolution (`GITHUB_TOKEN`/`GH_TOKEN`, `GITHUB_EVENT_PATH`), 65,535-character output guards, and forensics-first `--caseload` replay.
- **[Consistency & Flakiness Benchmarking](architecture/benchmarking.md):** Multi-trial stage stability evaluation, out-of-band developer harness boundary, upstream closure reuse with downstream namespace stripping, polymorphic 1D/2D subject keys, and flakiness dispersion metrics.
- **[Caseload Reporting & Pipeline Visualization (`report`)](architecture/report.md):** Read-only projection command outside the Caseload DAG transforming archived or piped `Caseload` envelopes (and optional `--telemetry` JSONL logs) into zero-dependency inline-SVG HTML reports, GFM + Mermaid summaries, or JSON projections.

### Node-by-Node Stage Specifications (`docs/architecture/nodes/`)
Comprehensive specifications for each pipeline stage:

- **[intake](architecture/nodes/intake.md):** Universal front door parsing diffs, target paths/globs, prospective intent queries, or whole-repo target scope (`--all-targets`) into `FileArtifact` records (Filing Feeder).
- **[discover](architecture/nodes/discover.md):** Path filter evaluating `trigger-policy-chain:` rules and declarative `<scope>/.canons/policy-chains.yaml` allow/deny policy against modified files, short-circuiting on zero matches, or compiling the full corpus via `--all-canons` (Filing Feeder).
- **[validate](architecture/nodes/validate.md):** Deterministic AST and YAML schema pre-flight linter for candidate canons or full corpus (Filing Feeder).
- **[configure](architecture/nodes/configure.md):** Local environment and provider credential normalizer (Environment Feeder).
- **[survey](architecture/nodes/survey.md):** Independent deterministic repository-identity contextualizer cataloging bounded workspace manifests and top-level docs via `survey-context-chain:` policy into `.survey` (Survey Feeder; standalone `{survey}` closure).
- **[census](architecture/nodes/census.md):** Independent deterministic repository-inventory cataloger traversing a target directory tree with workspace-hermetic `.gitignore` awareness, scoped `file-types.yaml` classification, bounded prefix peeking, and top-level directory rollups into `.census` (Inventory Feeder; standalone `{census}` closure).
- **[sample](architecture/nodes/sample.md):** Deterministic bounded repository sampler applying Hierarchical Equal-Splits Weighting with sibling-file bucketing and Efraimidis–Spirakis weighted sampling without replacement over `.census` under explicit file-count and character budgets into `.sample` (Inventory Feeder; standalone `{census, sample}` closure).
- **[probe](architecture/nodes/probe.md):** Diagnostic leaf measuring live provider reachability and roundtrip endpoint latency.
- **[classify](architecture/nodes/classify.md):** Lazy amortized semantic exhibit classification resolving `semantic-class:` trigger modifiers against the built-in `canons/semantic-classes.yaml` catalog merged downward with workspace-scoped `<scope>/.canons/semantic-classes.yaml` catalogs (Adjudication Track; also runnable standalone over `{intake, configure, classify}`).
- **[docket](architecture/nodes/docket.md):** Macro triage establishing subject-matter jurisdiction (`colorability_score >= 0.5`) over in-flight changes (Adjudication Track).
- **[admit](architecture/nodes/admit.md):** Micro triage establishing evidentiary admissibility (`admissibility_score >= 0.5`) per active case (Adjudication Track).
- **[dismiss](architecture/nodes/dismiss.md):** Pre-trial procedural dismissal and exemption screening dropping non-applicable, diff-unaffected, or sanctioned-exception exhibits and escalating unsanctioned exception claims into `trial` (Adjudication Track).
- **[vet](architecture/nodes/vet.md):** Pre-trial prima facie merits compliance vetting (`vetting_score >= 0.8`) clearing uncontested cases and binding contested cases over for `trial` (Adjudication Track).
- **[trial](architecture/nodes/trial.md):** Discriminative judgement and language-agnostic sub-span localization separating `vet`-contested false alarms (`cleared`), confirmed localized violations (`failed`), and ambiguous or `dismiss`-escalated disputes (`escalated`) as the single canonical manifest feeding `audit` (Adjudication Track).
- **[audit](architecture/nodes/audit.md):** Generative substantive adjudication consuming `.trial`—rendering exegesis-first decrees and remediations for pre-localized `failed` cases and full substantive adjudication for `escalated` cases (Adjudication Track).
- **[screen](architecture/nodes/screen.md):** Pre-apprise prospective inquiry firewall and eligibility screener gating `good_faith`, `in_scope` (grounded in `.survey`), `actionable`, and inquiry `kind` (Advisory Track).
- **[apprise](architecture/nodes/apprise.md):** Prospective design-time procedural notice identifying governing canons intersecting prospective intent (Advisory Track).
- **[advise](architecture/nodes/advise.md):** Generative advisory opinion capstone synthesizing applicable canons, `.survey` repo identity, and deduplicated `references:` into a cold-read pre-flight brief (Advisory Track).

---

## 3. The Pipeline Stages at a Glance

| Node / Verb | Track | Capability / Engine | Cost Profile | Gate Rule |
| :--- | :--- | :--- | :--- | :--- |
| `intake` | Filing Feeder | Local parser | 0 tokens, local | Parsed context; fails on corrupted stream |
| `discover` | Filing Feeder | Path matcher | 0 tokens, local | Matches > 0; short-circuits (exit 0) on 0 candidates; fails fast (exit 2) on invalid policy or scoped catalogs |
| `validate` | Filing Feeder | AST linter | 0 tokens, local | 0 syntax errors; fails fast (exit 1) on canon error or (exit 2) on invalid policy or scoped catalogs |
| `configure` | Environment Feeder | Config resolver | 0 tokens, local | Valid config; fails fast (exit 2) on missing keys |
| `survey` | Survey Feeder | Policy & file cataloger | 0 tokens, local | Bounded `.survey` payload; exits 0 (including 0 matches) |
| `census` | Inventory Feeder | Workspace-hermetic tree cataloger | 0 tokens, local | Deterministic `.census` inventory; exits 0 (including empty/truncated/skipped interior); fails fast (exit 2) on inaccessible root or invalid `file-types.yaml` |
| `sample` | Inventory Feeder | Equal-Splits + Efraimidis–Spirakis sampler | 0 tokens, local | Deterministic `.sample` subset with coverage & skip provenance; exits 0 (including empty/binary-only/skipped candidates); fails fast (exit 2) on invalid bounds, seed, root, or caseload |
| `probe` | Diagnostic Leaf | Network probe | 0 tokens, single-shot ping | Reachable; fails fast (exit 2) on unreachable |
| `classify` | Adjudication Track | [`Discriminator`](architecture/providers.md#2-canonical-providermodel-grammar--protocol-bound-capabilities) | 0 output tokens (lazy; 0 calls if unreferenced) | Multi-label `scores >= --classify-threshold` (symmetric default); exits 0 if all canons pruned; fails fast (exit 2) on invalid scoped `semantic-classes.yaml` or unknown slug |
| `docket` | Adjudication Track | [`Discriminator`](architecture/providers.md#2-canonical-providermodel-grammar--protocol-bound-capabilities) | 0 output tokens | `colorability_score >= 0.5`; exits 0 if empty |
| `admit` | Adjudication Track | [`Discriminator`](architecture/providers.md#2-canonical-providermodel-grammar--protocol-bound-capabilities) | 0 output tokens | `admissibility_score >= 0.5`; exits 0 if no exhibits |
| `dismiss` | Adjudication Track | [`Discriminator`](architecture/providers.md#2-canonical-providermodel-grammar--protocol-bound-capabilities) | 0 output tokens | Construct absent, diff-unaffected, or sanctioned `Exception` $\implies$ dismissed; unsanctioned exception $\implies$ escalated into `trial`; else retained for `vet` |
| `vet` | Adjudication Track | [`Discriminator`](architecture/providers.md#2-canonical-providermodel-grammar--protocol-bound-capabilities) | 0 output tokens | `vetting_score >= 0.8` $\implies$ vetted (0), else contested (1) |
| `trial` | Adjudication Track | [`Discriminator`](architecture/providers.md#2-canonical-providermodel-grammar--protocol-bound-capabilities) | 0 output tokens | Dual affirmative scores (`compliant_score` / `violates_score`): `cleared` (0), localized `failed` (1), or `escalated` (1, including `dismiss.escalated` passthrough) |
| `audit` | Adjudication Track | [`Generator`](architecture/providers.md#2-canonical-providermodel-grammar--protocol-bound-capabilities) | Generative, `trial` `failed` & `escalated` only | Consumes `.trial`: exegesis-first on `failed`, full adjudication on `escalated`; `compliance_score >= 0.5` $\implies$ pass (0), else fail (1) |
| `screen` | Advisory Track | [`Discriminator`](architecture/providers.md#2-canonical-providermodel-grammar--protocol-bound-capabilities) | 0 output tokens | Screens `outcome` & `kind`; standalone exits 0; downstream halts `adversarial` (exit 1) & short-circuits `out_of_scope`/`non_actionable` (exit 0) |
| `apprise` | Advisory Track | [`Discriminator`](architecture/providers.md#2-canonical-providermodel-grammar--protocol-bound-capabilities) | 0 output tokens | Determines prospective governing canons; exits 0 (or 1 if `screen` halts `adversarial`) |
| `advise` | Advisory Track | [`Generator`](architecture/providers.md#2-canonical-providermodel-grammar--protocol-bound-capabilities) | Generative, single-turn synthesis | Synthesizes applicable canons into cold-read advisory brief; exits 0 (or 1 if `screen` halts `adversarial`) |

---

## 4. Doc-Driven Architecture

Architectural contracts for individual subsystems and pipeline stages are maintained directly as living specifications under [`docs/architecture/`](architecture/overview.md). All design decisions, data models, and functional invariants are documented authoritatively before code implementation.

