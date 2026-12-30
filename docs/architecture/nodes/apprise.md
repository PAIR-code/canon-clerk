# Statutory Apprisal (`apprise`)

**Status:** Authoritative Architectural Standard  
**Core Domain Engine:** Caseload Domain Engine  
**Driving Adapter:** CLI (`apprise`)

---

## 1. Domain Concept & Role (`core`)

`apprise` performs **Prospective Jurisprudential Screening: Statutory Apprisal for Design-Time Guidance** across all candidate canons matching the prospective target scope.

In the court clerkship taxonomy, `apprise` represents the court exercising its **Apprisal Authority** (*Jurisdictio Notificatoria*). Rather than functioning as a trial judge hearing evidence on past infractions (the contentious `audit` path), `apprise` acts as the **Clerk of the Court apprising parties of governing rules**. It receives a prospective design inquiry—formulated as planned file targets and design intent—and determines which canons claim subject-matter jurisdiction over the planned work, providing contributors and AI coding agents with pre-flight notice of governing statutes before implementation begins.

- **Imperative Verb:** `apprise`
- **Court Clerkship Role:** Statutory apprisal, procedural notice, jurisdictional applicability determination, and tripartite Pass-2 salience triage.
- **Metric Pair & Pass-2 Salience Signals:** `apprisal_score` (number [0.0, 1.0]) and `apprisal_summary` (string rationale justifying prospective jurisdiction and salience posture), plus optional Pass-2 tripartite salience scores on applicable canons (`direct_conflict_score`, `latent_omission_score`, `design_constraint_score` in `[0.0, 1.0]`) folded deterministically into `salience_status` (`"salient"` vs. `"baseline"`).
- **Core Questions:**
  - *Pass 1 (Jurisdiction):* *"Given this prospective design intent and target scope, does this canon have a colorable claim of jurisdiction over the planned work?"*
  - *Pass 2 (Salience Triage):* *"Among applicable canons grounded in repository identity (`.survey`), does the intent directly contradict this canon, omit a required artifact/safeguard, or does this canon impose a substantive upfront design constraint on the proposal?"*

---

## 2. Dependencies & Prerequisites (`core`)

```mermaid
flowchart LR
    subgraph Inputs["Inputs"]
        Validate["validate (Filing Feeder)<br/><code>.validation</code>"]
        Screen["screen (Advisory Track)<br/><code>.screening</code>"]
        Survey["survey (Survey Feeder)<br/><code>.survey</code>"]
        Config["configure (Environment Feeder)<br/><code>.config</code>"]
        Params["Stage Flags<br/><i>(--apprise-threshold, --apprise-batch-size,<br/>--apprise-concurrency, --screen-*, --survey-*,<br/>--intent, --provider, --apprise-model)</i>"]
    end

    Validate --> Apprise["apprise<br/><b>(Current Node)</b><br/><code>.apprisal</code>"]
    Screen --> Apprise
    Survey --> Apprise
    Config --> Apprise
    Params --> Apprise

    Apprise --> Notice["Statutory Notice Report<br/><i>(Applicable canons & guidance, Exit 0)</i>"]
    Apprise -. "zero candidates / out_of_scope / non_actionable" .-> EmptyNotice["Fast Exit (No-op 0)<br/><i>Short-circuited before apprisal</i>"]
    Apprise -. "adversarial inquiry" .-> AdversarialHalt["Firewall Halt (Exit 1)<br/><i>Halted by screen</i>"]
    Apprise -. "missing or blank intent" .-> UsageError["Usage Error<br/><i>(Intent-required guard, Exit 2)</i>"]

    style Apprise fill:#1f6feb,stroke:#58a6ff,stroke-width:2px,color:#fff
    style EmptyNotice stroke-dasharray: 5 5
    style AdversarialHalt stroke-dasharray: 5 5
    style UsageError stroke-dasharray: 5 5
```

- **Direct Prerequisites:**
  - `validate` ([Filing Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track): validated candidate canons in `caseload.discovery.candidate_canons` and `caseload.validation`).
  - `screen` ([Advisory Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track): `.screening` inquiry firewall and categorical kind; short-circuits `out_of_scope`/`non_actionable` with exit `0` and halts `adversarial` with exit `1`).
  - `survey` ([Survey Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track): bounded `.survey.files` repository identity used to ground Pass-2 salience triage; gracefully degrades to intent + scope when `.survey` is absent or empty via `--no-survey-context` or a pre-populated `--caseload`).
  - `configure` ([Environment Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track): resolved `screen` and `apprise` node model bindings in `caseload.config.nodes` and verified provider credentials).
- **Transitive Prerequisites:** `intake`, `discover`.
- **The Intent-Required Invariant & Default `--all-canons` Scope:** Statutory apprisal strictly requires a non-empty prospective design `intent` (`--intent <text>`, `--github-issue [<number>]`, or pre-populated `.intake.intent`); omitting intent or supplying blank whitespace fails fast with exit code `2`. When non-empty design intent is supplied **without** an explicit target or canon scope (`TARGETS`, `-`, `--diff`, `--all-targets`, `--all-canons`, `--canon`, or pre-populated upstream `.discovery`), `apprise` defaults discovery to `--all-canons` so contributors and agents do not miss cross-cutting canons before they know every file they will touch. When explicit targets or canon filters *are* supplied, existing scoped discovery behavior is preserved.
- **Branch Independence & Pruning:**
  - Evaluates without requiring code diffs, patches, or work-in-progress (WIP) exhibits.
  - Feeds directly into the generative capstone [`advise`](advise.md) when invoked via `canon-clerk advise` (or `--caseload` replay), while pruning `advise` during standalone `canon-clerk apprise`.
  - Decoupled from the [Adjudication Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track): prunes all contentious adjudication stages from execution.
  - Diagnostic leaf `probe` is never scheduled.

---

## 3. Caseload Contribution & Data Plane Constraints

### Caseload Delta
`apprise` populates the `.apprisal` namespace on the cumulative `Caseload` envelope with prospective statutory notice records:

- **Per-Canon Apprisal Assessments (`assessments`):** A deterministic map keyed by candidate canon identifier. Each assessment captures:
  - `apprisal_summary`: rationale explaining why the canon does or does not govern the planned design intent and target scope (annotated with Pass-2 salience provenance when applicable).
  - `apprisal_score`: continuous Pass-1 jurisdiction probability in `[0.0, 1.0]`.
  - `apprisal_status`: deterministically derived Pass-1 status (`"applicable"` when `apprisal_score >= threshold`, otherwise `"dismissed"`).
  - Optional Pass-2 salience triage fields (populated on `"applicable"` canons after Pass 2; omitted on `"dismissed"` canons and legacy caseloads):
    - `salience_status`: deterministically derived `"salient"` or `"baseline"`.
    - `direct_conflict_score`: continuous `[0.0, 1.0]` probability that the intent as stated directly contradicts or violates the canon.
    - `latent_omission_score`: continuous `[0.0, 1.0]` probability that carrying out the planned work strictly as written would overlook a required companion artifact, safeguard, or contract mandated by the canon.
    - `design_constraint_score`: continuous `[0.0, 1.0]` probability that the canon imposes a substantive upfront design constraint on this proposal (architectural/I/O boundary, dependency/runtime prohibition, interface/CLI contract, or security/trust boundary) that should shape planning because ignoring it would be costly to rework later, as opposed to routine ambient hygiene.
- **Effective Thresholds (`apprisal_threshold`, `direct_conflict_threshold`, `latent_omission_threshold`, `design_constraint_threshold`):** Optional normalized `[0.0, 1.0]` decision thresholds applied during Pass-1 jurisdiction (`--apprise-threshold`) and Pass-2 tripartite salience folding, persisted so offline consumers and counterfactual calibration sweeps can reproduce every gate (omitted on legacy caseloads or when Pass 2 did not run).

### Data Plane & Domain Short-Circuit Invariants
1. **Deterministic Status Derivation:** The `apprise` model emits only `apprisal_summary` and `apprisal_score`; the domain engine deterministically evaluates the score against `--apprise-threshold` to assign `apprisal_status` (`"applicable"` vs. `"dismissed"`).
2. **Completion-Order-Independent Deterministic Folding:** Whether candidate canons are evaluated in a single aggregate call or partitioned into concurrent batches, all per-canon assessments fold into a deterministic lexicographically ordered `assessments` map. Identical per-canon model outputs produce byte-for-byte identical `.apprisal` records regardless of batch partitioning or in-flight batch completion order.
3. **Empty Candidate Short-Circuit:** If `.discovery.candidate_canons` is empty, the engine attaches an empty `.apprisal` record (`assessments: {}`) and terminates immediately with exit code `0`, dispatching zero model calls.

---

## 4. Process & Domain Logic (`core`)

1. **Intent Verification, Default Scope Resolution & Candidate Canon Early Exit:**  
   Verifies that non-empty prospective design intent is present on `caseload.intake.intent` alongside resolved discovery scope in `caseload.discovery` (which defaults to `all-canons` when no explicit target scope or pre-populated `.discovery` is supplied). Extracts `candidate_canons` from `caseload.discovery` (resolved from full-corpus `--all-canons`, prospective target paths, globs, or explicit canon selection). If `candidate_canons` is empty, attaches an empty `.apprisal` record (`assessments: {}`) and short-circuits immediately with exit code `0`.
2. **Discriminative `Noul` Screening (`Discriminator` Required):**  
   Evaluates candidate canons against the prospective design intent and target scope context using the stage's projected model specifier (resolved from `caseload.config.nodes.apprise` at the composition boundary), which strictly requires a `Discriminator` model ([`../providers.md` §2–§3](../providers.md#2-canonical-providermodel-grammar--protocol-bound-capabilities)):
   - **Shared-Context Parallel `Noul` Evaluation:** Encodes the prospective design intent and target scope once as shared filing context and evaluates parallel per-canon applicability hypotheses (`nouls`) in a single forward pass with zero output tokens, surfacing deterministic statutory invariant notices on applicable canons while automatically partitioning oversized candidate sweeps according to the active model's `DecisionBudgetProfile` ([`../providers.md` §4](../providers.md#4-decisionbudgetprofile--per-profile-execution-defaults)), overridable via `--apprise-batch-size`.
   - **Bounded In-Flight Concurrency, Telemetry & Contextual Diagnostics:** Executes batches concurrently up to `--apprise-concurrency` (profile default per [`../providers.md` §4](../providers.md#4-decisionbudgetprofile--per-profile-execution-defaults)) over the shared pooled provider transport ([`../transport.md`](../transport.md)), emitting `ProviderRetry`, incremental `StageProgress`, and per-call `ModelCall` telemetry while deterministically merging per-batch assessments into `.apprisal.assessments` regardless of completion order and summing multi-batch token accounting into `StageFinish`. Unrecoverable or retry-exhausted batch failures fail fast and annotate `(batch k/N)` directly in the error diagnostic whenever multiple batches were scheduled.
3. **Deterministic Pass-1 Threshold Gating (`apprisal_score >= --apprise-threshold`):**  
   Each candidate canon's calibrated `Noul` probability is clamped into `[0.0, 1.0]` alongside a deterministic statutory notice summary (`apprisal_summary`), and the core domain engine deterministically evaluates the continuous score against the threshold to assign `apprisal_status`:
   - Canons scoring $\ge$ the active `--apprise-threshold` establish prospective jurisdiction and are marked `apprisal_status: "applicable"`.
   - Canons scoring $<$ the active `--apprise-threshold` are marked `apprisal_status: "dismissed"`.
4. **Pass-2 Tripartite Multi-`Noul` Salience Triage (`"applicable"` Canons Only):**  
   When one or more canons survive Pass 1 as `"applicable"`, `apprise` executes a second zero-output-token discriminative pass strictly over the `"applicable"` canons—grounded in `.intake.intent`, target scope, and bounded `.survey.files` (truncated to respect the active model's `DecisionBudgetProfile` state ceiling, and degrading cleanly to intent + scope when `.survey` is absent or empty)—evaluating three orthogonal binary `Noul` hypotheses per canon across `DecisionBudgetProfile`-bounded concurrent batches:
   1. **`direct_conflict`:** Does the intent as stated directly contradict or violate this canon?
   2. **`latent_omission`:** If an implementer carried out the planned work strictly as written, would they overlook a required companion artifact, safeguard, or contract mandated by this canon that is not explicitly addressed in the intent?
   3. **`design_constraint`:** Does this canon impose a substantive upfront design constraint on this proposal (architectural/I/O boundary, dependency/runtime prohibition, interface/CLI contract, or security/trust boundary) that should shape planning because ignoring it would be costly to rework later, as opposed to routine ambient hygiene?
   - **Deterministic Salience Folding & `references:` Blind-Spot Guard:** Each `"applicable"` canon classifies as `salience_status: "salient"` iff **any** of the following hold (and `"baseline"` otherwise):
     1. `direct_conflict_score >= direct_conflict_threshold`, **or**
     2. `latent_omission_score >= latent_omission_threshold`, **or**
     3. `design_constraint_score >= design_constraint_threshold`, **or**
     4. The canon declares one or more frontmatter `references:` paths (unconditional cross-file blind-spot guard so contradictions grounded in `SPEC.md`, `Cargo.toml`, or `README.md` are never dropped before `advise` reads their `references:`).
   - All Pass-2 per-canon scores and `salience_status` fold deterministically into `.apprisal.assessments` regardless of batch completion order, and multi-pass token accounting sums into `StageFinish`.
5. **Token Economy & Batch Scaling:** Both Pass 1 and Pass 2 execute as discriminative forward passes with zero output tokens per batch, scaling across large candidate canon sets via concurrent batches while pruning universal ambient baselines upstream of generative `advise`.

---

## 5. Driving Adapter: CLI

The CLI exposes `apprise` as the primary entry point for design-time and pre-flight planning:

```bash
# 1. Full-corpus apprisal from design intent alone (defaults to --all-canons):
canon-clerk apprise --intent "Refactor authentication to round-robin between providers"

# 2. Inline design intent narrowed to prospective target paths:
canon-clerk apprise --intent "Refactor authentication to round-robin between providers" "src/auth" "src/frontend"

# 3. Streaming newline-delimited prospective target paths via standard input ('-'):
git diff origin/main --name-only | canon-clerk apprise --intent "Rotate auth provider" -

# 4. Running against an upstream Caseload file:
canon-clerk apprise --caseload upstream-discovery.json

# 5. Tab-separated compact records for shell scripting:
canon-clerk apprise --intent "Add CLI output flag" src/cli --format compact

# 6. Machine-readable JSON output for AI Agent prompt injection:
canon-clerk apprise --intent "Add Kafka event bus" --json

# 7. Partition large candidate sets into concurrent batches of 15 canons:
canon-clerk apprise --intent "Add CLI output flag" src/cli --apprise-batch-size 15 --apprise-concurrency 4

# 8. Ingest a GitHub Issue as prospective inquiry (GitHub Actions `on: issues` or local CLI):
canon-clerk apprise --github-issue
canon-clerk apprise --github-issue 397 --github-repo PAIR-code/canon-clerk
```

### Intent-Required Guard & Default `--all-canons` Scope
`canon-clerk apprise` enforces an **Intent-Required Guard**: invoking `apprise` strictly requires a non-empty prospective design `intent` (`--intent <TEXT>`, `--github-issue [<NUMBER>]`, or pre-populated `.intake.intent`). Naked invocation (`canon-clerk apprise`), supplying target/canon scope without `--intent` or `--github-issue`, or passing blank/whitespace-only `--intent` fails fast with exit code `2` (Usage Error) and prints actionable remediation guidance:
```text
error: Prospective apprisal requires a non-empty design intent (`--intent <TEXT>`).
  Hint: Pass `--intent <TEXT>` describing the planned work (defaults to `--all-canons`, or narrow with
        target paths / `--canon <PATH|GLOB>`), or supply `--caseload <PATH|->` with `.intake.intent` populated.
```

When non-empty design intent is supplied without an explicit target scope (`TARGETS`, `-`, `--diff`, `--all-targets`) or pre-populated upstream `.discovery`, `apprise` automatically resolves discovery in `all-canons` mode (still honoring explicit canon filters such as `--canon <PATH|GLOB>`, `--no-standard-canons`, or `--canon-name`). The resolved `all-canons` discovery mode is surfaced transparently in the `stylish` Pipeline Funnel Receipt and in `.discovery.mode` (`"all-canons"`) in JSON output.

When discovery matches zero candidate canons, the command attaches an empty `.apprisal` record (`assessments: {}`) and short-circuits cleanly with exit code `0` without invoking `validate` or requiring provider credentials (`GEMINI_API_KEY`).

### CLI Flags & Environment
- `TARGETS` / `-` (Positional): Prospective target file paths, directories, globs, or `-` to read newline-delimited target paths from standard input.
- `--intent <TEXT>`: Inline prospective architectural design intent or plan description (overrides formatted issue text when paired with `--github-issue`).
- `--github-issue [<NUMBER>]`: Opt-in native GitHub Issue inquiry source populating `.intake.intent` (mutually exclusive with `--github-pr`; does not populate `.intake.linked_issues`; see [`../github.md` §7](../github.md#7-github-issue-inquiry-ingestion---github-issue)). Bare `--github-issue` reads `$GITHUB_EVENT_PATH` with zero API calls; `--github-issue <NUMBER>` fetches `GET /repos/{owner}/{repo}/issues/{number}` using `GITHUB_TOKEN`/`GH_TOKEN`, `--github-repo`/`GITHUB_REPOSITORY`, and `GITHUB_API_URL`.
- `--github-repo <OWNER/REPO>`: Target GitHub repository slug (fallback env: `GITHUB_REPOSITORY`) used by numbered `--github-issue <NUMBER>` and `--github-pr`.
- **Shared Filing Source & Metadata Controls:** Accepts the shared filing source and metadata flags defined in [`intake.md` §5](intake.md#5-driving-adapter-cli).
- **Shared Canon Selection Controls:** Accepts the shared canon selection scope flags defined in [`discover.md` §5](discover.md#5-driving-adapter-cli).
- **Transitive Survey & Screen Controls:** Accepts `--survey-context <GLOB>`, `--no-survey-context`, `--survey-max-file-chars <COUNT>`, `--survey-max-total-chars <COUNT>` ([`survey.md` §5](survey.md#5-driving-adapter-cli)), `--screen-model <PROVIDER:MODEL>`, and `--screen-threshold <FLOAT>` ([`screen.md` §5](screen.md#5-driving-adapter-cli)).
- `--apprise-threshold <FLOAT>` (fallback env: `CANON_CLERK_APPRISE_THRESHOLD`; config key: `nodes.apprise.threshold`): Prospective applicability threshold in `[0.0, 1.0]` (symmetric screening default). Ambiguous unqualified `--threshold` and out-of-closure [Adjudication Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) stage flags are rejected with exit code `2` per the [Stage-Prefixed Flag Scoping Contract](../scheduling.md#pattern-c-the-stage-prefixed-flag-scoping-contract).
- `--apprise-batch-size <COUNT>` (`CANON_CLERK_APPRISE_BATCH_SIZE`; config key: `nodes.apprise.batchSize`): Positive integer (`>= 1`) capping candidate canons evaluated per model call (profile defaults and cascade in [`../providers.md` §4](../providers.md#4-decisionbudgetprofile--per-profile-execution-defaults)).
- `--apprise-concurrency <COUNT>` (`CANON_CLERK_APPRISE_CONCURRENCY`; config key: `nodes.apprise.concurrency`): Positive integer (`>= 1`) bounding concurrent in-flight batch calls (profile defaults and cascade in [`../providers.md` §4](../providers.md#4-decisionbudgetprofile--per-profile-execution-defaults)).
- **Shared Provider, Model, Credential, Endpoint & Thinking Controls:** Accepts `--apprise-model` and shared provider/credential/endpoint/thinking overrides per [`../providers.md` §5](../providers.md#5-shared-provider-credential-endpoint--thinking-controls) (resolved JIT only when validated candidate canons exist).
- **Shared Transport Controls:** Accepts `--timeout`, `--max-retries`, and `--max-backoff-ms` per [`../transport.md` §6](../transport.md#6-out-of-band-telemetry--cli-transport-controls).
- `-v` / `--verbose` (fallback env: `CANON_CLERK_VERBOSE`), `--log-file <PATH>` (fallback env: `CANON_CLERK_LOG_FILE`): Global diagnostic progress and structured JSONL telemetry stream options.
- `--format <stylish|json|compact>`: Output presentation format (default: `stylish`).
- `--sort <canon|score-asc|score-desc>`: Terminal presentation ordering for `stylish` and `compact` outputs (default: `canon`). `score-asc` and `score-desc` order assessments by `apprisal_score` (`f64::total_cmp`), tie-broken deterministically by `canon_path`; `--format json` and `--output-caseload` remain strictly canonical.
- `--caseload <PATH|->`: Ingests upstream `Caseload` JSON from file or `-` for standard input.
- `--output-caseload <PATH>`: Writes cumulative `Caseload` JSON to disk independently of terminal `stdout`.
- `--json`: Emits enriched `Caseload` JSON to `stdout` (equivalent to `--format json`).

### CLI Output Modes
- **`stylish` (Default):** Renders the **Pipeline Funnel Receipt** followed by the Statutory Apprisal summary listing `"salient"` applicable canons alongside their `apprisal_summary` rationales (ordered per `--sort`). When Pass-2 salience triage is present, `"baseline"` applicable canons are collapsed into a compact count line unless `-v` (`--verbose` / `CANON_CLERK_VERBOSE`) is active (mirroring `vet`'s `[vetted]` collapsing); legacy caseloads without Pass-2 fields display all `"applicable"` canons as before.
- **`compact`:** Emits unadorned tab-separated `<canon>\t<status>\t<score>\t<summary>` records (one candidate canon per line, ordered per `--sort`, defaulting to deterministic lexicographical order).
- **`json` / `--json`:** Emits the cumulative `Caseload` JSON envelope containing the populated `.apprisal` container.

### CLI Exit Codes
- **0:** Successful statutory apprisal (including clean zero-candidate short-circuits and `screen` `out_of_scope` / `non_actionable` short-circuits with `.apprisal` omitted).
- **1:** Candidate canon validation failure (`validation.has_errors` is `true`, evaluated before checking provider credentials), upstream `screen` adversarial firewall halt (`.screening.outcome == "adversarial"`, halting before any `apprise` model call with `.apprisal` omitted), or local workspace I/O runtime error.
- **2:** Usage error, intent-required guard violation (missing or blank design intent), conflicting `--github-pr` and `--github-issue`, missing/invalid GitHub token, repository, issue number, or `$GITHUB_EVENT_PATH` payload, PR-as-issue rejection, GitHub API fetch failure, invalid or out-of-range `--apprise-threshold`, invalid or zero `--apprise-batch-size` / `--apprise-concurrency`, invalid `--max-retries` / `--max-backoff-ms`, invalid `<provider>:<model>` specifier, rejected unqualified or out-of-closure stage flag, conflicting `stdin` operands, missing API credentials, or model provider error.

