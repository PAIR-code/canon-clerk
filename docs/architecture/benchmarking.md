# Consistency & Flakiness Benchmarking

**Status:** Authoritative Architectural Standard  
**Domain Concept:** Multi-Trial Heuristic Stability & Verdict-Flip Diagnostics

---

## 1. Executive Summary & Architectural Role

Static canon validation (`validate`) guarantees syntactic and structural conformance to `SPEC.md`, but cannot detect stochastic boundary instability when heuristic stages evaluate natural-language rules against realistic workloads. Across repeated evaluations ($N$ trials at `temperature: 0.0`), run-to-run classification variance (*flaky* subjects whose verdicts flip across trials) surfaces distinct classes of defects:

1. **Engine & Prompt Drift:** Autoregressive score drift across large candidate canon sets, compliance-vs.-jurisdiction rubric confusion, or missing frontmatter context.
2. **Latent Canon-Authoring Ambiguity:** Non-atomic invariants, ambiguous grammatical subjects, unobservable cognitive conditions, or overly narrow terminology that place unrelated changes near the stage's decision boundary.

The **Consistency & Flakiness Benchmark** domain service (`bench`) provides a repeatable, stage-polymorphic $N$-trial evaluation and statistical aggregation engine inside the core crate, paired with an out-of-band developer driving adapter (`scripts/bench-consistency.sh`).

### Stage Implementation Status

| Target Stage | Caseload Namespace | Subject Granularity | Live Trial Execution | Payload Extraction & Flakiness Aggregation |
| :--- | :--- | :--- | :--- | :--- |
| **`apprise`** | `.apprisal` | 1D (`canon_path`) | Active | Active (`applicable` vs. `dismissed`) |
| **`docket`** | `.docket` | 1D (`canon_path`) | Active | Active (`docketed` vs. `dismissed`) |
| **`admit`** | `.evidence` | 2D `(canon_path, exhibit_path)` | Active | Active (`admitted` vs. `excluded`) |
| **`vet`** | `.vetting` | 1D (`canon_path`) | Active | Active (`vetted` vs. `contested`) |
| **`trial`** | `.trial` | 1D (`canon_path`) | Active | Active (`cleared` vs. `failed` vs. `escalated`) |
| **`audit`** | `.verdict` | 1D (`canon_path`) | Active | Active (`pass` vs. `fail`) |

---

## 2. Hexagonal Boundary & Driving Adapter Separation

Canon Clerk preserves a strict boundary between the production review gate and developer benchmarking infrastructure:

- **Single-Verb Production CLI Invariant:** As established in [`overview.md`](overview.md#1-executive-summary-the-caseload-paradigm), subcommands on the shipped `canon-clerk` binary represent exclusively terminal stop points along the Caseload DAG. Multi-trial benchmarking is therefore exposed through a dedicated developer runner (`consistency_bench` / `scripts/bench-consistency.sh`) rather than adding non-DAG subcommands to `canon-clerk`.
- **Segregation from Hermetic Gates:** Executing live $N$-trial model sweeps requires network access, provider quotas, and API credentials. Keeping the benchmark runner separate from `./scripts/check.sh` guarantees that commit-stage and pull-request verification remain fast, offline, and deterministic, while still verifying all benchmark aggregation logic hermetically against mock providers during routine test suites.

```mermaid
flowchart LR
    subgraph DevAdapter ["Out-of-Band Developer Adapter"]
        Runner["consistency_bench CLI<br/>(scripts/bench-consistency.sh)"]
    end

    subgraph HexagonCore ["Core Crate Domain Services"]
        Upstream["Filing Feeder + Environment Feeder<br/>(Deterministic Upstream Closure)"]
        Bench["Consistency Benchmark Engine<br/>(N-Trial Loop, Telemetry Capture, Flakiness Stats)"]
        Stages["Heuristic Stage Engines"]
    end

    subgraph DrivenPort ["Driven Adapters"]
        Provider["Discriminator & Generator Model Providers<br/>(Configured Provider Profiles)"]
    end

    Runner --> Upstream
    Runner --> Bench
    Bench --> Stages
    Stages --> Provider
```

---

## 3. Single-Closure Preparation & Trial Isolation Invariants

To measure model and rubric stability without confounding filing noise or redundant filesystem work, every benchmark run enforces the following execution invariants:

```mermaid
flowchart TD
    Filing["Filing / Intent / --caseload"] --> Prep["Prepare Upstream Caseload Once<br/>(intake → discover → validate + configure)"]
    Prep --> Guard{"Candidate Canons > 0?"}
    Guard -- "No (0 Candidates)" --> Zero["Emit 0-Candidate Report<br/>(0 Model Calls · 0 Credentials · Exit 0)"]
    Guard -- "Malformed Canon AST" --> ValFail["Fail Fast (Exit 1)"]
    Guard -- "Valid Candidates" --> Strip["Strip Target & Downstream Stage Namespaces"]
    Strip --> Loop["For Each Configuration Spec & Trial t = 1..N"]
    Loop --> Eval["Execute Isolated Stage Trial<br/>(Capture StageFinish Latency & Token Usage)"]
    Eval --> Aggregate["Aggregate Subject Agreement, Sample StdDev & Flaky Subjects"]
```

1. **Shared Upstream Closure:** The deterministic [Filing Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) and [Environment Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) execute **once** prior to the trial loop. Consistent with the Guarded / Lazy Scheduling Invariant ([`scheduling.md`](scheduling.md#3-the-guarded--lazy-scheduling-invariant)), filings matching zero candidate canons complete cleanly with zero model calls and without requiring API credentials.
2. **Downstream Namespace Stripping:** Before executing each trial $t \in \{1, \dots, N\}$, the engine clears the target stage's namespace—and any downstream cascade namespaces—on the cloned upstream `Caseload` (e.g., clearing `.docket`, `.evidence`, `.vetting`, and `.verdict` when benchmarking `docket`). This prevents fast-forward skip short-circuits even when the operator supplies a previously completed `caseload.json` via `--caseload`.
3. **Comparative Configuration Sweeps:** A single invocation may specify multiple batching configurations (such as explicit `unbounded` / `0` single-turn baselines alongside bounded batch-size candidates and the active profile default). Every configuration in the sweep evaluates against the identical prepared upstream `Caseload` and workspace snapshot, isolating batch-partitioning and concurrency effects on flakiness rates and wall-clock latency.

---

## 4. Polymorphic Subject Identity & Statistical Contracts

### 1D Canon Keys vs. 2D Exhibit Keys
Different Caseload stages assess different evidentiary units:
- **1D Canon Scope (`apprise`, `docket`, `vet`, `trial`, `audit`):** Each trial yields one score, derived status, and rationale summary per candidate or active canon (`canon_path`). The optional `exhibit_path` attribute is omitted from serialized JSON records.
- **2D Canon–Exhibit Scope (`admit`):** Micro evidentiary triage evaluates individual candidate exhibits per active case (`(canon_path, exhibit_path)`). Serialized subject records populate both `canon_path` and `exhibit_path`, and human-readable reports render the composite identifier as `<canon_path> :: <exhibit_path>`.

### Exhibit Assessment Extraction & Upstream Cascade Preparation
In `admit` ([`nodes/admit.md`](nodes/admit.md#caseload-delta)), `.evidence.exhibits` records both `"admitted"` and `"excluded"` assessments with continuous `admissibility_score` values, preserving exact score distributions across trials. When benchmarking `admit` without a pre-populated `.docket`, the harness executes upstream `docket` once prior to the trial loop so all $N$ trials evaluate against an identical active docket. Similarly, when benchmarking `vet` ([`nodes/vet.md`](nodes/vet.md#caseload-delta)) or `audit` ([`nodes/audit.md`](nodes/audit.md#caseload-delta)) without a pre-populated `.evidence`, the harness executes upstream `docket` (if absent) and `admit` once prior to the trial loop so all $N$ trials evaluate against the identical admitted exhibit set. If any external or hand-crafted `Caseload` fixture omits excluded entries in a subset of trials, the aggregator computes the deterministic lexicographical union of observed `(canon_path, exhibit_path)` keys and backfills missing entries as `excluded` (`score: 0.0`).

### Statistical & Flakiness Definitions
- **Flakiness Classification (`is_flaky`):** A subject is classified as **flaky** if and only if its deterministically derived stage status varies across the $N$ completed trials (equivalently, modal status agreement $< 100\%$). For `audit`, flakiness detection operates strictly at the 1D per-canon gate verdict (`pass` vs. `fail`), so natural variations in remediation prose (`compliance_summary`, `CodeAnnotation.message`) or line-span coordinates across extended-thinking runs never register as verdict flips.
- **Modal Agreement Rate (`agreement_rate`):** Fraction of trials sharing the subject's most frequent status in $(0.0, 1.0]$ (`1.0` for unanimous `5/5` subjects; `0.6` for a `3/5` vs. `2/5` split).
- **Score Sample Standard Deviation (`score_stdev`):** Unbiased sample standard deviation across the $N$ continuous trial scores:
  $$
  s = \sqrt{\frac{1}{N - 1} \sum_{t=1}^{N} (x_t - \bar{x})^2}
  $$
  returning `0.0` when $N \le 1$. Configuration summaries report both the arithmetic mean (`mean_score_stdev`) and maximum (`max_score_stdev`) across all subjects.
- **Operational Telemetry Accounting:** Each trial executes inside an isolated stage telemetry scope, capturing exact `StageFinish` wall-clock `duration_ms` (`min`, `median`, `mean`, `max` across trials) and multi-batch aggregated token usage (`prompt_tokens`, `completion_tokens`, `reasoning_tokens`, `total_tokens`).
- **Deterministic Ordering:** Subject collections and flaky-subject breakdowns serialize in strict lexicographical order by `(canon_path, exhibit_path)`.

---

## 5. Developer Driving Adapter Contract

The `consistency_bench` CLI adapter (invoked via `./scripts/bench-consistency.sh`) adheres to all repository CLI ergonomics invariants:

- **Precedence Cascade:** Benchmark flags (`--stage`, `--trials`, `--provider`, `--model`, `--<node>-model`, `--threshold`, `--batch-size`, `--concurrency`, `--format`, `--include-stable`, `--output-json`) resolve with standard precedence: explicit CLI flags (`--model <provider:model>` overriding the benchmarked `--stage` node alongside per-node `--<node>-model` overrides for target and upstream cascade preparation) $\succ$ `CANON_CLERK_BENCH_*` environment variables (`CANON_CLERK_BENCH_MODEL`, `CANON_CLERK_BENCH_THRESHOLD`, `CANON_CLERK_BENCH_BATCH_SIZE`, `CANON_CLERK_BENCH_CONCURRENCY`) $\succ$ per-stage and provider environment variables (`CANON_CLERK_PROVIDER`, `CANON_CLERK_<NODE>_*` per [`providers.md` §4–§5](providers.md#4-decisionbudgetprofile--per-profile-execution-defaults)) $\succ$ host `config.json` (`defaults.*` and `nodes.<stage>.*` per [`nodes/configure.md`](nodes/configure.md#4-process--domain-logic-configuration)) $\succ$ built-in defaults (multi-trial default count, with provider, threshold, batch-size, and concurrency defaults inherited from [`providers.md` §4](providers.md#4-decisionbudgetprofile--per-profile-execution-defaults), plus `unbounded` / `0` supported on `--batch-size` for single-turn comparative sweeps). All model specifiers enforce strict `<provider>:<model>` formatting ([`providers.md` §2](providers.md#2-canonical-providermodel-grammar--protocol-bound-capabilities)).
- **Data vs. Diagnostic Stream Separation:** Per-trial execution progress (`[bench] ...`) writes exclusively to `stderr` (suppressed via `-q` / `--quiet`), while `stdout` emits uncorrupted Markdown diagnostic tables or canonicalized benchmark report JSON (`--json` / `--format json`). `--output-json <path>` archives the structured JSON report to disk independently of `stdout` so operators can view Markdown tables interactively while saving machine-readable artifacts.
- **Standardized Exit Codes:**
  - **`0`:** Benchmark completed across all configured trials (including zero-candidate, empty-docket, and zero-evidence short-circuits or runs where flaky subjects were observed—verdict flips are diagnostic data, not a process error).
  - **`1`:** Candidate canon failed static `validate` linting, or local runtime I/O error.
  - **`2`:** CLI usage error, invalid batch/trial/threshold specification, missing credentials, or upstream provider failure.

---

## 6. Semantic-Class Golden Calibration Harness

Alongside multi-trial flakiness benchmarking, the `bench` domain provides an out-of-band **Semantic-Class Golden Calibration Harness** (`classify_calibration` / `scripts/bench-classify-calibration.sh`) for empirically validating semantic-class definitions in `canons/semantic-classes.yaml` against a curated multi-label golden manifest (`tests/fixtures/classify-calibration/manifest.yaml`):

- **Production Fidelity & Candidate Sweeps:** Evaluates each golden exhibit through the same `classify` execution engine and budget profile as production runs, while supporting `--catalog <PATH>` overrides to A/B test candidate `semantic-classes.yaml` definitions without modifying the embedded catalog and `--scores-json <PATH>` to re-fold saved score matrices offline at alternative thresholds.
- **Quantitative Separation Metrics:** Reports per-slug precision, recall, F1, exact Mann-Whitney U AUROC, positive-vs.-negative score margin (`mean_pos - mean_neg`, `min_pos`, `max_neg`), directional cross-slug false-positive bleed pairs, and per-exhibit misclassifications in Markdown or JSON (`--output-json`).
- **Hermetic Offline Guard:** Routine `cargo test` runs validate golden manifest integrity, catalog coverage, and metrics computation hermetically without network calls or credentials.

---

## 7. Trial-Stage Golden Calibration Harness

To empirically calibrate affirmative-polarity compliance and violation nouls, sub-span localization, and candidate routing threshold bands ahead of the `trial` stage design, the `bench` domain provides an out-of-band **Trial-Stage Golden Calibration Harness** (`trial_calibration` / `scripts/bench-trial-calibration.sh`) backed by a labeled golden manifest (`tests/fixtures/trial-calibration/manifest.yaml`):

- **Affirmative-Polarity Dual-Noul Evaluation:** The harness evaluates shared-prefix `DecisionRequest` passes scoring both whole-exhibit and sub-span affirmative `compliant` and `violates` nouls across golden `vet_contested` violations, `vet_contested` false alarms, and `dismiss_escalated` exception exhibits, while `--scores-json <PATH>` lets developers re-fold saved score matrices offline at alternative threshold bands.
- **Separation & Localization Metrics:** The harness reports exact Mann-Whitney U AUROC, class score margins, anchor localization Hit@1 against ground-truth line ranges, and a candidate threshold-band sweep table in Markdown or JSON (`--output-json`).
- **Hermetic Offline Guard:** Routine `cargo test` runs verify golden manifest integrity, embedded canon resolution, sub-span tiling coverage, affirmative-polarity routing, and stubbed report generation without network calls or credentials.
