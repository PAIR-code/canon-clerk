# Semantic Exhibit Classification (`classify`)

**Status:** Authoritative Architectural Standard  
**Core Domain Engine:** Caseload Domain Engine  
**Driving Adapter:** CLI (`classify`)

---

## 1. Domain Concept & Role (`core`)

`classify` performs **Amortized Semantic Exhibit Classification** on the [Adjudication Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track). Positioned lazily between `validate` and `docket`, it evaluates candidate file exhibits against the declarative `canons/semantic-classes.yaml` vocabulary in a single parallel discriminative forward pass (`Discriminator` / `Noul`, zero output tokens) per unique exhibit, resolving pending `semantic-class:` leaf modifiers in `trigger-policy-chain:` before macro jurisdiction triage (`docket`).

In the court clerkship taxonomy, `classify` acts as the **Exhibits Intake Classifier** categorizing documents by functional genre and intended audience per the built-in semantic-class catalog ([`SPEC.md` §4.2](../../../SPEC.md#42-deterministic-derivation-rules)) so genre-specific statutes only docket against relevant documents.

- **Imperative Verb:** `classify`
- **Court Clerkship Role:** Multi-label semantic exhibit classification and deferred trigger-chain resolution.
- **Metric Family:** Positive-polarity continuous probabilities in `[0.0, 1.0]` keyed by canonical `<axis>:<slug>` semantic class identifiers per exhibit, deterministically folded against `--classify-threshold`.
- **Core Question:** *"Which canonical semantic document classes apply to this post-patch file exhibit?"*

---

## 2. Dependencies & Prerequisites (`core`)

```mermaid
flowchart LR
    subgraph Inputs["Inputs"]
        Validate["validate (Filing Feeder, pipeline mode)<br/><code>.validation</code>"]
        Intake["intake (Filing Feeder, standalone mode)<br/><code>.intake</code>"]
        Config["configure (Environment Feeder)<br/><code>.config.nodes.classify</code>"]
        Params["Stage Flags<br/><i>(--classify-threshold, --classify-concurrency,<br/>--classify-model, --classify-semantic-class)</i>"]
    end

    Validate --> Classify["classify<br/><b>(Current Node)</b><br/><code>.classification</code>"]
    Intake --> Classify
    Config --> Classify
    Params --> Classify

    Classify --> Docket["docket (Macro Triage)<br/><i>(Adjudication Track)</i><br/><code>.docket</code>"]
    Classify -. "standalone CLI" .-> ClassifyReport["Classification Report / JSON<br/><i>(Per-exhibit score matrix, Exit 0)</i>"]
    Classify -. "no unresolved semantic-class pairs" .-> LazySkip["Lazy Skip (Zero Tokens)<br/><i>Passes directly to docket</i>"]
    Classify -. "all canons pruned" .-> ZeroCandidates["Fast Exit (Zero Trials 0)<br/><i>Prunes downstream Adjudication Track</i>"]
    Classify -. "missing filing / config error" .-> UsageError["Usage / Config / Provider Error<br/><i>(Exit 2)</i>"]

    style Classify fill:#1f6feb,stroke:#58a6ff,stroke-width:2px,color:#fff
    style ClassifyReport stroke-dasharray: 5 5
    style LazySkip stroke-dasharray: 5 5
    style ZeroCandidates stroke-dasharray: 5 5
    style UsageError stroke-dasharray: 5 5
```

- **Standalone Closure (`{intake, configure, classify}`):** Zero dependency on `.canon.md` files, `discover`, or `validate`, enabling standalone inspection of how Canon Clerk classifies repository files even when no canon references `semantic-class:`. Loads and fail-fast validates discovered `<scope>/.canons/semantic-classes.yaml` catalogs from the trusted checkout (merged downward onto the built-in `canons/semantic-classes.yaml` vocabulary) and scores each target file against its enclosing scope's visible catalog (optionally narrowed via `--classify-semantic-class <slug>`, which evaluates each requested slug on every target whose enclosing scope defines it and fails fast with exit code `2` only when a requested slug is unknown across all targets' visible catalogs).
- **Pipeline Closure ([Adjudication Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track)):** Converges the [Filing Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) and [Environment Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), running lazily between `validate` and `docket` (or when `canon-clerk classify --caseload <PATH>` receives an envelope with `.discovery` populated). Evaluates only the union of `semantic-class:` slugs demanded by unresolved `(canon, exhibit)` pairs from `discover`.
- **Lazy Skip Invariant:** When executing downstream Adjudication Track stages ([`../overview.md` §2](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track)) and zero candidate canons from `discover` have unresolved `semantic-class:` pairs, `classify` is skipped at zero token and zero model-call cost (omitting `.classification` on the `Caseload` envelope).
- **Advisory Track & Diagnostic Isolation:** Pruned from Advisory Track and diagnostic closures per [`../scheduling.md`](../scheduling.md).

---

## 3. Caseload Contribution & Data Plane Constraints

### Caseload Delta
`classify` populates the `.classification` namespace on the cumulative `Caseload` envelope without mutating upstream `.discovery` (conforming to RFC 8259 JSON and POSIX.1-2017 workspace-relative paths):

- **Effective Threshold (`threshold`):** Normalized `[0.0, 1.0]` decision threshold (`--classify-threshold`, symmetric screening midpoint default) applied when folding raw scores into boolean class memberships.
- **Per-Exhibit Score Matrix (`scores`):** Deterministic ordered map keyed by repository-relative POSIX exhibit path, mapping each evaluated `<axis>:<slug>` semantic class to its calibrated continuous probability clamped to `[0.0, 1.0]`.
- **Resolved Pipeline Projection (Pipeline Mode Only, Omitted in Standalone Mode):**
  - `candidate_canons`: Stably sorted list of surviving candidate canons after resolving all pending `semantic-class:` trigger-policy-chain entries and applying `discover`'s bipartite `inspect:` plane retention rules.
  - `active_exhibits`: Pruned active exhibits retained by at least one surviving candidate canon.
  - `triggers_join`: Deterministic mapping from each surviving candidate canon to its resolved matched file paths and inspected metadata planes.

### Data Plane & Domain Short-Circuit Invariants
1. **Envelope Immutability:** Executing `classify` enriches `.classification` without mutating `.intake`, `.discovery`, or `.validation`. Downstream `docket` and `admit` read candidate canons, active exhibits, and `triggers_join` from `.classification` when populated, falling back directly to `.discovery` when `classify` was skipped or absent on legacy caseloads.
2. **Zero-Call `--caseload` Threshold Re-Folding:** When an incoming `--caseload` already carries `.classification.scores` covering all demanded `(exhibit, semantic_class)` pairs and the caller supplies a different `--classify-threshold`, `classify` re-folds the persisted raw scores locally with **zero model calls** and updates `.classification.threshold` and the resolved candidate/exhibit projection (invalidating downstream `.docket`/`.evidence`/`.vetting`/`.verdict` when the threshold changed).
3. **Completion-Order-Independent Deterministic Folding:** Concurrent per-exhibit `Discriminator` calls fold into lexicographically ordered `scores`, `candidate_canons`, `active_exhibits`, and `triggers_join`, producing byte-for-byte identical `.classification` envelopes regardless of worker completion order.
4. **Fail-Closed Non-Scannable Exhibits:** Deleted files, binary/non-UTF-8 files, and missing files on workspace-absent diff replays deterministically evaluate as non-matching for `semantic-class:` without invoking the model.
5. **All-Pruned Short-Circuit:** If pipeline resolution prunes `candidate_canons` to empty (`[]`), the engine attaches `.classification` and halts downstream Adjudication Track execution immediately with exit code `0`, scheduling zero downstream heuristic calls ([`../scheduling.md`](../scheduling.md)).

---

## 4. Process & Domain Logic (`core`)

1. **Built-In & Scoped Declarative Catalogs (`canons/semantic-classes.yaml` + `<scope>/.canons/semantic-classes.yaml`):**
   - Resolves canonical `<axis>:<slug>` descriptions (from which `classify` synthesizes each discriminative `Noul` question) and alias validation hints per exhibit against the exhibit's enclosing scope chain (merging `<scope>/.canons/semantic-classes.yaml` downward onto the immutable built-in catalog per [`SPEC.md` §4.2](../../../SPEC.md#42-deterministic-derivation-rules), [`SPEC.md` §7.6](../../../SPEC.md#76-scoped-semantic-class-catalogs-canonssemantic-classesyaml), and [`../policy.md`](../policy.md)). Because canons only match exhibits in their own scope and ancestor/built-in slugs are strictly immutable, every demanded `(exhibit, slug)` resolves unambiguously without collision across disjoint sibling scopes while keeping `.classification.scores` keyed by `(exhibit, slug)`. Under `--workspace-state base`, `<scope>/.canons/semantic-classes.yaml` files are always read strictly from the trusted checkout on disk and never patched from untrusted diffs.
2. **Whole Post-Patch File Context (Not Diff Hunks Alone):**
   - Document genre and audience are whole-document properties. For each unique exhibit requiring classification, `classify` materializes the post-patch UTF-8 file content (reconstructed in memory via the `--workspace-state base` diff overlay per [`../exhibits.md` §3](../exhibits.md#3-workspace-state--in-memory-patch-overlay), paired with its repository-relative POSIX path) and bounds it deterministically to the active model's `DecisionBudgetProfile` state character ceiling ([`../providers.md` §4](../providers.md#4-decisionbudgetprofile--per-profile-execution-defaults)).
3. **Amortized `O(E)` Parallel `Noul` Evaluation (`Discriminator` Required):**
   - Evaluates each unique scannable exhibit once across its required semantic class hypotheses in a single discriminative forward pass (zero output tokens) using `caseload.config.nodes.classify`, strictly requiring a `Discriminator` model ([`../providers.md` §2–§3](../providers.md#2-canonical-providermodel-grammar--protocol-bound-capabilities)).
   - Dispatches per-exhibit calls concurrently up to `--classify-concurrency` over the shared pooled provider transport ([`../transport.md`](../transport.md)), emitting `ProviderRetry`, `StageProgress`, per-call `ModelCall`, and `StageFinish` (`stage: "classify"`) telemetry.
4. **Deterministic Trigger-Policy-Chain Resolution:**
   - In pipeline mode, folds each exhibit's raw scores against `--classify-threshold` (`score >= threshold`) and delegates pending trigger-chain resolution and bipartite `inspect:` plane retention to the shared policy and discovery contracts ([`../policy.md`](../policy.md), [`./discover.md`](./discover.md)) to recompute surviving `candidate_canons`, `active_exhibits`, and `triggers_join`.

---

## 5. Driving Adapter: CLI

```bash
# 1. Standalone classification of target files across the full built-in vocabulary:
canon-clerk classify README.md AGENTS.md docs/architecture/overview.md

# 2. Standalone classification narrowed to specific semantic classes:
canon-clerk classify docs/ --classify-semantic-class diataxis:tutorial --classify-semantic-class audience:ai

# 3. Pipeline classification from an upstream Caseload:
canon-clerk classify --caseload caseload-3.json --json

# 4. Zero-call threshold re-folding on a cached Caseload:
canon-clerk docket --caseload caseload-classified.json --classify-threshold 0.70

# 5. Compact tab-separated score output:
canon-clerk classify docs/guide.md --format compact
```

### CLI Flags & Environment
- `TARGETS` / `-` (Positional): Target file paths, directories, globs, or `-` for newline-delimited stdin paths (alongside shared filing source flags `--diff`, `--all-targets`, `--workspace-state`).
- `--classify-semantic-class <SLUG>` (repeatable, standalone `classify` only): Narrow standalone classification to one or more canonical slugs from the built-in `canons/semantic-classes.yaml` or visible `<scope>/.canons/semantic-classes.yaml` catalogs (evaluating each slug on targets whose enclosing scope defines it, and failing fast with exit code `2` with scope-aware hints if unknown across all targets).
- `--classify-threshold <FLOAT>` (fallback env: `CANON_CLERK_CLASSIFY_THRESHOLD`; config key: `nodes.classify.threshold`): Classification decision threshold in `[0.0, 1.0]` (symmetric screening midpoint default).
- `--classify-concurrency <COUNT>` (`CANON_CLERK_CLASSIFY_CONCURRENCY`; config key: `nodes.classify.concurrency`): Positive integer (`>= 1`) bounding concurrent per-exhibit model calls (profile defaults per [`../providers.md` §4](../providers.md#4-decisionbudgetprofile--per-profile-execution-defaults)).
- **Shared Provider, Model, Credential & Endpoint Controls:** Accepts `--classify-model` (`CANON_CLERK_CLASSIFY_MODEL`, `nodes.classify.model`) and shared provider controls per [`../providers.md` §5](../providers.md#5-shared-provider-credential-endpoint--thinking-controls). Accepted transitively on downstream Adjudication Track commands and rejected with exit code `2` on out-of-closure commands per [`../scheduling.md`](../scheduling.md).
- **Shared Transport, Telemetry & Output Controls:** Inherits standard retry/timeout, telemetry/logging, and Caseload I/O controls defined in [`../transport.md`](../transport.md) and [`../overview.md`](../overview.md), alongside `--format <stylish|json|compact>`.

### CLI Output Modes
- **`stylish` (Default):** Renders the Pipeline Funnel Receipt (when in pipeline mode) followed by a per-exhibit semantic classification table listing matched classes (`>= threshold`) and their `[0.0, 1.0]` scores (plus full score breakdown when `-v` is set or in standalone mode).
- **`compact`:** Emits unadorned tab-separated `<exhibit>\t<semantic_class>\t<matched|unmatched>\t<score>` records sorted lexicographically by `(exhibit, semantic_class)`.
- **`json` / `--json`:** Emits the cumulative `Caseload` JSON envelope containing `.classification`.

### CLI Exit Codes
- **0:** Exhibits classified and `.classification` attached (including zero-change, lazy-skip, and all-pruned short-circuits).
- **1:** Candidate canon validation failure (when running over an unvalidated pipeline caseload) or local workspace I/O runtime error.
- **2:** Usage error, missing filing source, unknown `--classify-semantic-class` slug, invalid `--classify-threshold` / `--classify-concurrency`, invalid `<provider>:<model>` specifier, missing API credentials, or model provider error.
