# DAG Scheduling & Execution Semantics

**Status:** Authoritative Architectural Standard  
**Domain Concept:** Dependency Closure Calculation & Scheduling

---

## 1. Executive Summary

Canon Clerk's subcommands represent **terminal stop points** along a Directed Acyclic Graph (DAG) with an auxiliary diagnostic leaf.

Under Canon Clerk's Hexagonal Architecture ([`overview.md` §3](overview.md#3-hexagonal-architecture-the-cli-driving-adapter-vs-core-domain-processing)), **individual DAG stages are implemented as pure domain services** inside the core and pipeline crates (independent of CLI flags, host environment variables, `~/.config` resolution, live provider construction, and terminal formatting), while **the CLI Scheduler in the driving adapter orchestrates static per-track dependency closures**—composing the [Feeder Branches](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) with statically typed track spines, fast-forward invalidation, guarded JIT `configure`, and terminal provenance receipts. Because the scheduler accepts injectable environment maps, stored configuration, workspace snapshots, and provider ports, both live CLI runs and offline hermetic test harnesses execute identical closure, pruning, and short-circuit semantics.

Instead of running a monolithic pipeline that redundantly requires network connectivity and API keys for purely local operations, the scheduler executes only the **transitive dependency closure** for the requested terminus node and prunes unneeded branches.

---

## 2. Transitive Dependency Closures & Pruning

Operating over the canonical DAG topology defined in [`overview.md` §2](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), the scheduler computes minimal ancestor subgraphs per terminal stop point:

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

### Dependency Closure Calculation
When an operator or CI workflow executes a subcommand $T$, the runner constructs the minimal ancestor subgraph $\text{Closure}(T)$ required to evaluate $T$ (branch and track labels follow the canonical taxonomy in [`overview.md` §2](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track)):

| Terminus Node ($T$) | Transitive Dependency Closure $\text{Closure}(T)$ | Pruned Branches & Nodes |
| :--- | :--- | :--- |
| `intake` | $\{\text{intake}\}$ | [Environment Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Survey Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Inventory Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Diagnostic Leaf](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), downstream [Filing Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Adjudication Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Advisory Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) |
| `discover` | $\{\text{intake}, \text{discover}\}$ | [Environment Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Survey Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Inventory Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Diagnostic Leaf](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), `validate`, [Adjudication Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Advisory Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) |
| `validate` | $\{\text{intake}, \text{discover}, \text{validate}\}$ | [Environment Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Survey Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Inventory Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Diagnostic Leaf](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Adjudication Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Advisory Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) |
| `configure` | $\{\text{configure}\}$ | [Filing Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Survey Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Inventory Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Diagnostic Leaf](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Adjudication Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Advisory Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) |
| `survey` | $\{\text{survey}\}$ | [Filing Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Environment Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Inventory Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Diagnostic Leaf](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Adjudication Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Advisory Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) |
| `census` | $\{\text{census}\}$ | [Filing Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Environment Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Survey Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), `sample`, [Diagnostic Leaf](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Adjudication Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Advisory Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) |
| `sample` | $\{\text{census}, \text{sample}\}$ | [Filing Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Environment Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Survey Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Diagnostic Leaf](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Adjudication Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Advisory Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) |
| `probe` | $\{\text{configure}, \text{probe}\}$ | [Filing Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Survey Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Inventory Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Adjudication Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Advisory Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) |
| `classify` | $\{\text{intake}, \text{configure}, \text{classify}\}$ *(standalone)*; $\{\text{intake}, \text{discover}, \text{validate}, \text{configure}, \text{classify}\}$ *(with `.discovery` caseload)* | [Survey Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Inventory Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Diagnostic Leaf](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Advisory Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), downstream [Adjudication Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) |
| `docket` | $\{\text{intake}, \text{discover}, \text{validate}, \text{configure}, \text{classify}^*, \text{docket}\}$ | [Survey Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Inventory Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Diagnostic Leaf](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Advisory Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), downstream [Adjudication Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) |
| `admit` | $\{\text{intake}, \text{discover}, \text{validate}, \text{configure}, \text{classify}^*, \text{docket}, \text{admit}\}$ | [Survey Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Inventory Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Diagnostic Leaf](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Advisory Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), downstream [Adjudication Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) |
| `dismiss` | $\{\text{intake}, \text{discover}, \text{validate}, \text{configure}, \text{classify}^*, \text{docket}, \text{admit}, \text{dismiss}\}$ | [Survey Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Inventory Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Diagnostic Leaf](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Advisory Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), downstream [Adjudication Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) |
| `vet` | $\{\text{intake}, \text{discover}, \text{validate}, \text{configure}, \text{classify}^*, \text{docket}, \text{admit}, \text{dismiss}, \text{vet}\}$ | [Survey Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Inventory Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Diagnostic Leaf](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Advisory Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), `trial`, `audit` |
| `trial` | $\{\text{intake}, \text{discover}, \text{validate}, \text{configure}, \text{classify}^*, \text{docket}, \text{admit}, \text{dismiss}, \text{vet}, \text{trial}\}$ | [Survey Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Inventory Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Diagnostic Leaf](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Advisory Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), `audit` |
| `audit` | $\{\text{intake}, \text{discover}, \text{validate}, \text{configure}, \text{classify}^*, \text{docket}, \text{admit}, \text{dismiss}, \text{vet}, \text{trial}, \text{audit}\}$ | [Survey Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Inventory Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Diagnostic Leaf](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Advisory Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) |
| `screen` | $\{\text{intake}, \text{survey}, \text{configure}, \text{screen}\}$ | `discover`, `validate`, [Inventory Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Diagnostic Leaf](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Adjudication Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), downstream [Advisory Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) |
| `apprise` | $\{\text{intake}, \text{discover}, \text{validate}, \text{survey}, \text{configure}, \text{screen}, \text{apprise}\}$ | [Inventory Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Diagnostic Leaf](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Adjudication Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), `advise` |
| `advise` | $\{\text{intake}, \text{discover}, \text{validate}, \text{survey}, \text{configure}, \text{screen}, \text{apprise}, \text{advise}\}$ | [Inventory Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Diagnostic Leaf](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Adjudication Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) |

### Transitive Closure Pruning Rules
1. **Environment Feeder Independence from Filing:** The [Environment Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) and [Diagnostic Leaf](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) execute with zero knowledge of Git diffs, modified files, or repository canons.
2. **Filing Feeder Independence from Environment:** The [Filing Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) executes with zero knowledge of AI providers, model configurations, or API credentials.
3. **Diagnostic Isolation:** `probe` is never scheduled during [Adjudication Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) or [Advisory Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) runs, eliminating unnecessary health-check latency prior to screening.
4. **Plenary Corpus Validation (`--all-canons`):** When `validate` is invoked with `--all-canons`, the [Filing Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) executes with full corpus scope—promoting all discoverable workspace canons to `candidate_canons` and verifying the entire statutory corpus without requiring diffs or code changes.

---

## 3. The Guarded / Lazy Scheduling Invariant

When executing toward a converged [Adjudication Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) or [Advisory Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) target, both the [Filing Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) and the [Environment Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) are required ancestors. However, running `configure` unconditionally at startup would break a critical engineering invariant: **PRs touching un-governed files must pass in CI without requiring API credentials or external secret provisioning.**

To uphold this guarantee, the scheduler enforces the **Guarded / Lazy Scheduling Invariant**:

```mermaid
flowchart TD
    Start["Invoke Converged Target (e.g. audit)"] --> S1["intake<br/>(Ingest diffs & file paths)"]
    S1 --> S2["discover<br/>(Check exists: preconditions & evaluate trigger-policy-chain:)"]
    S2 --> Check{"Candidate Canons > 0?"}
    
    Check -- "No (0 Matches)" --> ShortCircuit["Short-Circuit Exit 0<br/>(PR touches un-governed files)<br/><b>0 Tokens · Local · 0 Credentials</b>"]
    Check -- "Yes" --> S3["validate<br/>(Validate candidate canon ASTs)"]
    
    S3 --> SyntaxCheck{"AST / Schema Valid?"}
    SyntaxCheck -- "Malformed" --> Fail1["Exit 1 (Fail Fast · 0 Tokens)"]
    SyntaxCheck -- "Valid" --> S4["configure (JIT Evaluation)<br/>(Resolve active provider keys & models)"]
    
    S4 --> ConfigCheck{"Credentials Present?"}
    ConfigCheck -- "Missing" --> Fail2["Exit 2 (Fail Fast · Configuration Error)"]
    ConfigCheck -- "Valid" --> S5["docket (Active Screening)"]
```

### Sequential Invariant Guarantees:
1. **`intake` and `discover` execute first.** If zero candidate canons match the modified paths and state preconditions, Canon Clerk immediately logs `0 candidate canons matched` and exits with code `0`.
2. **The [Environment Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) is never evaluated if candidates count is zero.** Fork pull requests, documentation updates, and changes to un-governed directories succeed locally with zero tokens and without configured provider credentials (`GEMINI_API_KEY` / `TYPESAFE_API_KEY`).
3. **`validate` evaluates candidate syntax before credentials are checked.** If a canon contains YAML or markdown errors, the runner fails fast with exit code `1` before loading provider credentials.
4. **`configure` resolves JIT with closure-exact node bindings and credential sufficiency** only when valid candidate canons exist and heuristic evaluation is imminent. `configure` resolves the active default provider (`--provider <slug>` $\succ$ `CANON_CLERK_PROVIDER` $\succ$ `defaults.provider` $\succ$ `"google"`) and each closure node's `<provider>:<model>` binding along the 4-level per-node specificity cascade, verifying credentials strictly for the providers referenced by the heuristic nodes executed in that closure (for example, allowing `--provider typesafe` with `TYPESAFE_API_KEY` alone to execute `apprise`, `docket`, `admit`, and `vet` without `GEMINI_API_KEY`, while failing fast with exit code `2` on `audit` unless `audit` is provisioned with a `Generator` model and its provider credential). When `--caseload` chains a partial upstream closure into a downstream command (`vet` $\to$ `audit`), downstream `audit` preserves pre-populated upstream node bindings and resolves `audit` JIT, invalidating upstream/downstream stages only when an upstream stage's model or active provider is explicitly overridden.
5. **Stage-seam concurrency drains to zero and remains thread-identity isolated.** Multi-unit [heuristic stages](overview.md#5-the-caseload-pipeline-nodes) execute bounded concurrent work uniformly within each stage over the shared pooled provider requester ([`transport.md`](transport.md)) and drain all in-flight worker activity—including waking any cooldown-parked sibling workers upon cooperative stage abort—before advancing to the next DAG node, guaranteeing that upstream cardinality (`1` unit vs. `N` units) never alters the transport liveness or execution behavior of downstream stages.

---

## 4. Execution Ergonomics: Telescoping vs. Unix Pipelining

Canon Clerk provides two ergonomic execution patterns:

### Pattern A: Telescoping Backfill Mode (Default Interactive & CI)
When a developer or CI job invokes a downstream terminus naked:
```bash
git diff origin/main | canon-clerk audit --diff -
```
The runner:
1. Initializes a blank `Caseload`.
2. Resolves the transitive closure for `audit`: `[intake, discover, validate, configure, docket, admit, vet, audit]`.
3. Executes each node in-memory sequentially according to the guarded scheduling invariant.
4. Returns the final verdict and exit code.

### Pattern B: Composable Unix Pipelining (`--caseload <path|->`)
For distributed build systems, caching servers, or debugging sessions, every subcommand accepts an existing `Caseload` record via `--caseload <path|->` and emits the updated Caseload via `--json`:

```bash
# 1. Deterministic Filing Feeder on developer machine (offline, no keys):
git diff origin/main | canon-clerk intake --diff - --json > caseload-1.json
canon-clerk discover --caseload caseload-1.json --json > caseload-2.json
canon-clerk validate --caseload caseload-2.json --json > caseload-3.json

# 2. Heuristic Screening & Adjudication in CI worker:
canon-clerk configure --caseload caseload-3.json --json > caseload-4.json
canon-clerk docket --caseload caseload-4.json --json > caseload-5.json
canon-clerk admit --caseload caseload-5.json --json > caseload-6.json
canon-clerk vet --caseload caseload-6.json --output-caseload caseload-7.json \
  || canon-clerk audit --caseload caseload-7.json
```

### Pattern C: The Stage-Prefixed Flag Scoping Contract
To prevent cross-stage parameter leakage in telescoping cascades, all stage-specific model, threshold, batching, and concurrency options use **explicit stage-prefixed flags**:
- **Per-Node Model (`--<node>-model <provider:model>`):** `--screen-model`, `--apprise-model`, `--advise-model`, `--classify-model`, `--docket-model`, `--admit-model`, `--dismiss-model`, `--vet-model`, `--trial-model`, `--audit-model`
- **Per-Node Threshold (`--<node>-threshold <float>`):** `--classify-threshold`, `--screen-threshold`, `--docket-threshold`, `--admit-threshold`, `--vet-threshold` *(asymmetric high-confidence default)*, `--trial-clear-threshold` / `--trial-fail-threshold` *(dual affirmative thresholds)*, `--audit-threshold`, `--apprise-threshold`
- **Per-Node Batch Size (`--<node>-batch-size <count>`):** `--apprise-batch-size`, `--docket-batch-size`
- **Per-Node Concurrency (`--<node>-concurrency <count>`):** `--classify-concurrency`, `--apprise-concurrency`, `--docket-concurrency`, `--admit-concurrency`, `--dismiss-concurrency`, `--vet-concurrency`, `--trial-concurrency`, `--audit-concurrency`
- **Repository Survey Controls (`--survey-*` / `--no-survey-context`):** `--survey-context <glob>`, `--no-survey-context`, `--survey-max-file-chars <count>`, `--survey-max-total-chars <count>` (accepted strictly on closures containing `survey`; rejected with exit code `2` on all out-of-closure commands).
- **Repository Census Controls (`--census-*`):** `--census-max-files <count>`, `--census-max-depth <count>` (accepted strictly on closures containing `census`; rejected with exit code `2` on all out-of-closure commands).
- **Repository Sample Controls (`--sample-*`):** `--sample-strategy <strategy>`, `--sample-max-files <count>`, `--sample-max-file-chars <count>`, `--sample-max-total-chars <count>`, `--sample-seed <seed>` (accepted strictly on closures containing `sample`; rejected with exit code `2` on all out-of-closure commands).

#### Scoping & Validation Invariants:
1. **Transitive Acceptance on Evaluation Closures:** An evaluation subcommand accepts a stage-prefixed flag if and only if that stage exists within its transitive dependency closure (while standalone `configure` and `probe` accept all heuristic `--<node>-model` flags to inspect and probe full bench configurations):
   - `canon-clerk audit` accepts `--audit-*`, `--trial-*`, `--vet-*`, `--dismiss-*`, `--admit-*`, and `--docket-*` flags because `docket`, `admit`, `dismiss`, `vet`, and `trial` precede `audit`.
   - `canon-clerk trial` accepts `--trial-*`, `--vet-*`, `--dismiss-*`, `--admit-*`, and `--docket-*` flags.
   - `canon-clerk vet` accepts `--vet-*`, `--dismiss-*`, `--admit-*`, and `--docket-*` flags.
   - `canon-clerk dismiss` accepts `--dismiss-*`, `--admit-*`, and `--docket-*` flags.
   - `canon-clerk admit` accepts `--docket-*` and `--admit-*` flags.
   - `canon-clerk docket` accepts `--docket-*` flags.
   - `canon-clerk screen` accepts `--screen-*` and `--survey-*` / `--no-survey-context` flags.
   - `canon-clerk apprise` accepts `--apprise-*`, `--screen-*`, and `--survey-*` / `--no-survey-context` flags.
   - `canon-clerk advise` accepts `--advise-model`, `--apprise-*`, `--screen-*`, and `--survey-*` / `--no-survey-context` flags (and rejects [Adjudication Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) stage-prefixed flags with exit code `2`).
2. **Strict Rejection (Exit 2):** Any subcommand whose closure does NOT execute a stage rejects that stage's flags with exit code `2` (Usage Error). For example:
   - `canon-clerk discover --admit-threshold 0.7` $\implies$ Exit `2` (unexpected flag; prevents dead-letter configuration).
   - `canon-clerk vet --audit-model google:gemini-4-carbon` $\implies$ Exit `2` (`audit` is outside `vet`'s closure).
3. **No Unqualified or Retired Tier Aliases:** Ambiguous generic flags (`--threshold`, `--model`, `--batch-size`, `--max-canons-per-call`, `--concurrency`, `--max-concurrent-calls`) and retired tier flags (`--screener-model`, `--auditor-model`) are disallowed and fail fast with exit code `2`, directing the operator to `--provider <slug>` and the stage-prefixed `--<node>-*` alternatives.

---

## 5. Static Schedule Lookup Table

The scheduler determines the node sequence using a deterministic static table. For any terminus command, the runner evaluates nodes in the listed order, **fast-forwarding past any node whose corresponding section is already populated** on the incoming `Caseload`:

| Command Terminus | Guarded Execution Sequence | Fast-Forward Skip Property |
| :--- | :--- | :--- |
| `canon-clerk intake` | `[intake]` | Skips `intake` if `caseload.intake` present |
| `canon-clerk discover` | `[intake, discover]` | Skips `intake` if `caseload.intake` present;<br>Skips `discover` if `caseload.discovery` present |
| `canon-clerk validate` | `[intake, discover, validate]` | Skips `intake` if `caseload.intake` present;<br>Skips `discover` if `caseload.discovery` present;<br>Skips `validate` if `caseload.validation` present |
| `canon-clerk configure` | `[configure]` | Skips `configure` if `caseload.config` present |
| `canon-clerk survey` | `[survey]` | Skips `survey` if `caseload.survey` present (unless overridden via `--survey-*` / `--no-survey-context`) |
| `canon-clerk census` | `[census]` | Skips `census` if `caseload.census` present (unless overridden via `[path]` or `--census-*`) |
| `canon-clerk sample` | `[census, sample]` | Skips `census` if `caseload.census` present (unless overridden via `[path]` or `--census-*`);<br>Skips `sample` if `caseload.sample` present (unless overridden via `[path]`, `--census-*`, or `--sample-*`) |
| `canon-clerk probe` | `[configure, probe]` | Skips `configure` if `caseload.config` present;<br>Skips `probe` if `caseload.probe` present |
| `canon-clerk docket` | `[intake, discover, validate, configure, docket]` | Skips any node whose corresponding field (`.intake`, `.discovery`, `.validation`, `.config`, `.docket`) is already present |
| `canon-clerk admit` | `[intake, discover, validate, configure, docket, admit]` | Skips any node whose corresponding field is already populated |
| `canon-clerk dismiss` | `[intake, discover, validate, configure, docket, admit, dismiss]` | Skips any node whose corresponding field (`.intake`, `.discovery`, `.validation`, `.config`, `.docket`, `.evidence`, `.dismissal`) is already populated |
| `canon-clerk vet` | `[intake, discover, validate, configure, docket, admit, dismiss, vet]` | Skips any node whose corresponding field (`.intake`, `.discovery`, `.validation`, `.config`, `.docket`, `.evidence`, `.dismissal`, `.vetting`) is already populated |
| `canon-clerk trial` | `[intake, discover, validate, configure, docket, admit, dismiss, vet, trial]` | Skips any node whose corresponding field (`.intake`, `.discovery`, `.validation`, `.config`, `.docket`, `.evidence`, `.dismissal`, `.vetting`, `.trial`) is already populated |
| `canon-clerk audit` | `[intake, discover, validate, configure, docket, admit, dismiss, vet, trial, audit]` | Skips any node whose corresponding field is already populated |
| `canon-clerk screen` | `[intake, survey, configure, screen]` | Skips any node whose corresponding field (`.intake`, `.survey`, `.config`, `.screening`) is already present |
| `canon-clerk apprise` | `[intake, discover, validate, survey, configure, screen, apprise]` | Skips any node whose corresponding field (`.intake`, `.discovery`, `.validation`, `.survey`, `.config`, `.screening`, `.apprisal`) is already present |
| `canon-clerk advise` | `[intake, discover, validate, survey, configure, screen, apprise, advise]` | Skips any node whose corresponding field (`.intake`, `.discovery`, `.validation`, `.survey`, `.config`, `.screening`, `.apprisal`, `.advisory`) is already present |

### Missing Input Source Guard vs. Empty Stream Short-Circuit
The scheduler and CLI enforce strict input handling to distinguish operator error from legitimate no-ops:

1. **Missing Source Guard (Naked Invocation $\implies$ Exit 2):**  
   When a subcommand requiring filing context or explicit scope (any [Filing Feeder, Adjudication Track, or Advisory Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) subcommand) is invoked without file arguments, diff flags (`--diff`), intent flags (`--intent`), stream tokens (`-`), an incoming `--caseload`, or an explicit scope flag (`--all-canons`, `--all-targets`), execution immediately terminates with **exit code 2** (Usage Error) and prints actionable guidance. The CLI never silently hangs waiting for input on a TTY.

2. **Empty Stream Short-Circuit (Legitimate No-op $\implies$ Exit 0):**  
   When an operator explicitly designates an input source (e.g. `git diff origin/main | canon-clerk audit --diff -`) and that source produces zero changes:
   - `intake` records an empty filing (`diffs: {}`, `target_paths: []`).
   - `discover` intersects with empty target paths $\implies$ `candidate_canons: []`.
   - The runner logs `0 modified files; 0 candidate canons matched` and short-circuits cleanly with **exit code 0**.

3. **The Case or Controversy Invariant:**  
   The [Adjudication Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) evaluates the application of canons *as applied to a concrete change*. While statutory linting can operate in the abstract (`validate --all-canons`), running adjudication on a null intake (e.g. `canon-clerk docket --all-canons` without target files) is rejected with **exit code 2**: a court cannot open an active docket or hold a trial without an underlying complaint or controversy. In contrast, the [Advisory Track](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) (`apprise`) operates under **Statutory Apprisal Authority**, taking prospective design intent queries—optionally narrowed to prospective target paths or defaulting to `--all-canons`—to determine governing statutes.

### Short-Circuit Fast Exit Conditions
Across the pipeline, the following deterministic short-circuit conditions trigger early termination:
1. **At `discover`:** If `candidate_canons` is empty $\implies$ Exit `0` immediately (`intake` and `discovery` attached to emitted Caseload; downstream nodes skipped).
2. **At `validate`:** If `validation.has_errors == true` $\implies$ Exit `1` immediately (malformed canon syntax; zero tokens spent).
3. **At `docket`:** If `active_docket` is empty $\implies$ Exit `0` immediately (all candidate canons dismissed at macro screening; zero trials scheduled).
4. **At `admit`:** If all active cases retain zero admitted exhibits $\implies$ Exit `0` immediately (no admissible evidence; zero trials scheduled).
5. **At `dismiss`:** If `retained_cases` and `escalated_cases` are both empty (all active cases dismissed) $\implies$ Exit `0` immediately (zero `vet` or `audit` model calls). If `retained_cases` is empty while `escalated_cases` is non-empty, `vet` short-circuits with zero model calls and `audit` adjudicates strictly `escalated_cases`.
6. **At `vet` / `trial` (cascading into `audit`):** If `.vetting.contested_cases` and `.dismissal.escalated_cases` are both empty $\implies$ `trial` emits an empty `.trial` with zero model calls and `audit` folds `vetted_cases` into a passing `.verdict` with zero `audit` model calls. If `trial` clears every contested case (`failed_cases` and `escalated_cases` are both empty) $\implies$ `audit` folds `vetted_cases` and `cleared_cases` into a passing `.verdict` and exits `0` immediately with zero `audit` model calls.
7. **At `screen` (cascading into `apprise` / `advise`):** If `.screening.outcome` is `"out_of_scope"` or `"non_actionable"` $\implies$ Exit `0` immediately (`apprise`/`advise` skipped, `.apprisal`/`.advisory` omitted). If `.screening.outcome` is `"adversarial"` $\implies$ Fail fast with Exit `1` immediately (`apprise`/`advise` halted, `.apprisal`/`.advisory` omitted).
8. **At `apprise`:** If `candidate_canons` is empty $\implies$ Exit `0` immediately (all candidate canons dismissed at discovery; empty apprisal brief attached to emitted Caseload).
9. **At `advise`:** If `.apprisal` contains zero `"applicable"` canons $\implies$ Exit `0` immediately (empty `.advisory` record attached; zero generator calls).

---

## 6. The Pipeline Funnel Provenance Contract (Terminal Receipts)

To prevent the **"Silent Zero" / "Mysterious Clean Run"** anti-pattern—where an operator or CI runner receives an empty pass (`0 violations found`) without knowing which upstream filter caused the zero—the CLI adapter enforces the **Pipeline Funnel Provenance Contract**.

### The Ergonomic Principle: No Unexplained Zeroes
A zero-result or clean run can occur at any stage along the DAG:
1. **At `intake`:** An invalid or un-matched target path produced a null filing.
2. **At `discover`:** Target paths did not match any canon triggers, or state preconditions (`exists:`) were unmet.
3. **At `validate`:** Candidate canons failed AST linting (aborts with Exit 1).
4. **At `docket`:** Canons were dismissed during macro triage as uncolorable for the change.
5. **At `admit`:** Diff hunks and files failed admissibility thresholds (insufficient relevant evidence).
6. **At `vet`:** Active cases passed prima facie compliance vetting on the papers (`contested_cases: []`, zero `audit` trials required).
7. **At `audit`:** Contested exhibits were adjudicated compliant with canon statutes (or satisfied declared `Exception` clauses).

### The Funnel Receipt Format
When a multi-stage command runs in human-readable mode (default TTY stdout), the terminal output prints a compact **Pipeline Funnel Receipt** summarizing the operational watermark of every executed ancestor node in the closure (grouping closure nodes that share identical resolved models on the `configure` line, and surfacing `(all-canons)` on the `discover` line whenever trigger matching was bypassed):

```text
Pipeline Provenance:
  ✓ intake    : 1 target file ingested ('src/parser.rs', 45 diff lines)
  ✓ discover  : 3 candidate canons matched triggers (14 canons un-triggered)
  ✓ validate  : 3 candidate canons valid (0 errors, 0 warnings)
  ✓ configure : docket, admit, vet 'google:gemini-decision-2'; audit 'google:gemini-4-carbon'
  ✓ docket    : 2 case(s) colorable (1 dismissed, threshold 0.50)
  ✓ admit     : 2 exhibit(s) admitted across 2 case(s) (0 excluded, threshold 0.50)
  ✓ vet       : 2 case(s) vetted, 0 contested (threshold 0.80)
  ⊘ audit     : 2 vetted, 0 trials scheduled (fast-forward: all active cases vetted)

Verdict: PASS (2 passed, 0 failed)
```

### Fast-Exit and Short-Circuit Watermarks
When an early exit or pass-through occurs, downstream stages are explicitly marked with `(fast-forward: <reason>)` or `skipped (...)`, immediately surfacing the exact filtering stage:

```text
Pipeline Provenance:
  ✓ intake    : 1 target file ingested ('docs/faq.md')
  ⊘ discover  : 0 candidate canons matched triggers (17 canons evaluated)
  ⊘ validate  : (fast-forward: zero candidate canons)
  ⊘ configure : (fast-forward: zero candidate canons)
  ⊘ docket    : (fast-forward: zero candidate canons)
  ⊘ admit     : (fast-forward: zero candidate canons)
  ⊘ vet       : (fast-forward: zero candidate canons)
  ⊘ audit     : (fast-forward: zero candidate canons)

Verdict: PASS (0 candidate canons governing target files)
```

### Machine-Readable Provenance (`--json`)
When invoked with `--json`, the serialized output is the cumulative `Caseload` structure. Because each executed stage preserves its own namespace (`caseload.intake`, `caseload.discovery`, `caseload.docket`, `caseload.evidence`, `caseload.vetting`, `caseload.verdict`), programmatic consumers and CI pipelines receive bit-for-bit full provenance across every filter step without specialized flags.
