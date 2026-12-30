# Prima Facie Compliance Vetting (`vet`)

**Status:** Authoritative Architectural Standard  
**Core Domain Engine:** Caseload Domain Engine  
**Driving Adapter:** CLI (`vet`)

---

## 1. Domain Concept & Role (`core`)

`vet` performs **Prima Facie Compliance Vetting** on the papers for all active cases retaining admissible evidence. In the court clerkship taxonomy, it represents the clerk reviewing admitted case files against canon statutes to clear uncontested, plainly compliant filings (`vetted`) on the papers while binding genuinely disputed or suspected-violation cases (`contested`) over for full judicial trial (`audit`).

- **Imperative Verb:** `vet`
- **Court Clerkship Role:** Pre-trial prima facie merits compliance vetting on retained admitted exhibits.
- **Metric Pair:** `vetting_score` (direct merits compliance score in `[0.0, 1.0]`), optional `evidence_sufficient_score` (discriminative evidence-sufficiency score in `[0.0, 1.0]`), optional `revet_outcome` (selective context-enriched re-vetting outcome), and `vetting_summary` (string rationale with clearance provenance).
- **Core Question:** *"Given the retained admitted exhibits, statutory grounding references, and governing Normative Invariant, is the shown evidence sufficient (promoting to selective full-file re-vetting if not) and does the filing directly comply on the merits?"*

---

## 2. Dependencies & Prerequisites (`core`)

```mermaid
flowchart LR
    subgraph Inputs["Inputs"]
        Admit["admit (or --caseload)<br/><code>.evidence</code>"]
        Params["Stage Flags<br/><i>(--vet-threshold, --vet-concurrency,<br/>--admit-threshold, --docket-threshold, --provider,<br/>--vet-model, --admit-model, --docket-model)</i>"]
    end

    Admit --> Vet["vet<br/><b>(Current Node)</b><br/><code>.vetting</code>"]
    Params --> Vet

    Vet --> Audit["audit (Judicial Adjudication)<br/><i>(Contested Cases Only)</i><br/><code>.verdict</code>"]
    Vet -. "standalone CLI (0 contested)" .-> VettedGate["Compliant Pre-Flight Gate<br/><i>(All cases vetted, Exit 0)</i>"]
    Vet -. "standalone CLI (≥1 contested)" .-> ContestedGate["Contested Filing Gate<br/><i>(Bound over for audit, Exit 1)</i>"]
    Vet -. "empty docket or zero admitted exhibits" .-> ZeroCases["Fast Exit (0 Active Cases)<br/><i>(Exit 0, prunes audit trials)</i>"]
    Vet -. "missing filing" .-> UsageError["Usage Error<br/><i>(Case-or-Controversy guard, Exit 2)</i>"]

    style Vet fill:#1f6feb,stroke:#58a6ff,stroke-width:2px,color:#fff
    style VettedGate stroke-dasharray: 5 5
    style ContestedGate stroke-dasharray: 5 5
    style ZeroCases stroke-dasharray: 5 5
    style UsageError stroke-dasharray: 5 5
```

- **Direct Prerequisites:**
  - `dismiss` (retained cases and exhibits in `caseload.dismissal`, or `admit` in `caseload.evidence` when chaining a pre-populated `--caseload` directly from `admit`).
  - `configure` ([Environment Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track): resolved closure node bindings in `caseload.config.nodes` and verified provider credentials, evaluated JIT only when retained cases require vetting).
- **Transitive Prerequisites:** `intake`, `discover`, `validate`, `docket`, `admit`.
- **The Case or Controversy Invariant:** As an [Adjudication Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) stage, `vet` evaluates compliance *as applied to a concrete filing*. Naked invocations or canon-only invocations lacking an underlying filing (`caseload.intake`) fail fast with exit code `2`.
- **Pruned from Execution:** `probe`, `apprise`, downstream judicial adjudication (`audit`).

---

## 3. Caseload Contribution & Data Plane Constraints

### Caseload Delta
`vet` populates the `.vetting` namespace on the cumulative `Caseload` envelope with prima facie merits compliance assessments across `.dismissal.retained_cases` (or `.evidence.active_cases` when `.dismissal` was bypassed via `--caseload`):

- **Per-Case Vetting Assessments (`cases`):** A deterministic RFC 8259 JSON object keyed by active canon identifier (`canon_path`). Each assessment records `vetting_summary` (discriminative model score summary and clearance provenance), continuous direct-compliance `vetting_score` in `[0.0, 1.0]`, optional `evidence_sufficient_score` in `[0.0, 1.0]` (emitted as the conservative conjunctive minimum initial-vetting evidence-sufficiency probability across slices; omitted on oversized fail-safe contests), optional `revet_outcome` (RFC 8259 snake_case string token—`"cleared"`, `"remained_contested"`, or `"skipped_budget_exceeded"`—emitted strictly when selective context-enriched re-vetting was triggered for the case), and deterministically derived `vetting_status` (`"vetted"` iff every evaluated slice clears via initial slice vetting or selective context-enriched re-vetting; otherwise `"contested"`). Each assessment additionally records an optional deterministic `exhibit_scores` map keyed by retained file exhibit path, persisting the normalized `[0.0, 1.0]` per-file discriminative `Noul` score (`vetting_score`; omitted when empty, on metadata-only cases, or on oversized fail-safe contests). When discriminative vetting clears one or more exhibit slices or files while leaving a proper subset contested, the assessment additionally records `contested_exhibits`—a stably sorted, deduplicated list of retained file exhibit paths belonging to the un-cleared slice(s) or file(s)—so downstream `audit` can prune summarily vetted exhibits rather than re-adjudicating clean files (`contested_exhibits` is omitted when `"vetted"` or when all sliceable retained file exhibits remain contested). When span-level localization identifies one or more contested topological spans within a contested file (`direct < --vet-threshold`), the assessment also records `contested_spans`—a deterministically sorted list of `{ path, start_line, end_line, score }` records ordered by `(path, start_line, end_line)` with 1-based post-image target-file line coordinates (`start_line >= 1`, `end_line >= start_line`; deleted-only spans anchored to the hunk's post-image start line `L..L`, and `score = span_direct_score`)—enabling both shift-left coding agents to inspect localized hotspots directly from `vet` and downstream `audit` to render structural breadcrumb skeletons (`contested_spans` is omitted when `"vetted"` or empty).
- **Vetted Cases (`vetted_cases`):** Stably sorted list of canon identifiers whose `vetting_status` is `"vetted"`. When cascading into `audit`, `vetted_cases` not also present in `.dismissal.escalated_cases` carry forward directly into `.verdict` without invoking `audit`'s model using `vetting_score` per [`audit.md` §3](audit.md#data-plane--adjudication-invariants).
- **Contested Cases (`contested_cases`):** Stably sorted list of canon identifiers whose `vetting_status` is `"contested"`, establishing the merits-contested cases bound over for isolated generative `audit` trials alongside `.dismissal.escalated_cases`.
- **Effective Thresholds (`threshold`, `evidence_sufficient_threshold`):** Optional normalized `[0.0, 1.0]` thresholds applied during vetting—direct-compliance (`--vet-threshold`) and context-enriched re-vet promotion (`evidence_sufficient_threshold`)—persisted so offline consumers such as `report` and counterfactual calibration sweeps faithfully reproduce all routing gates.

### Data Plane & Domain Short-Circuit Invariants
1. **Admitted-Only Zero-Leakage Isolation & Reference Grounding:** `vet` evaluates strictly `.evidence.active_cases` using only each case's `"admitted"` exhibits (annotated unified diff hunks or numbered workspace file snapshots, plus admitted filing metadata planes) alongside workspace `references:` resolved within the canon's monorepo `<scope>/` (applying the fail-closed in-memory patch overlay under `--workspace-state base` per [`../exhibits.md` §3](../exhibits.md#3-workspace-state--in-memory-patch-overlay)). Excluded exhibits (`"excluded"`) never enter vetting prompts.
2. **Conservative High-Confidence Threshold (`--vet-threshold`):** Unlike symmetric midpoint triage and adjudication gates ([`../overview.md` §4](../overview.md#4-the-clerkship-sequence-colorability--admissibility--vetting--compliance)), `vet` enforces an asymmetric high-confidence direct-compliance bar. Borderline or ambiguous filings (`vetting_score < --vet-threshold`) classify as `"contested"` so `audit` can evaluate subtle `Exception` clauses, synthesize contributor `Remediation` prose, and anchor 1-based `CodeAnnotation` spans.
3. **Completion-Order-Independent Deterministic Folding:** Concurrent per-case vetting calls fold into a lexicographically ordered `cases` map alongside stably sorted `vetted_cases` and `contested_cases`, guaranteeing byte-for-byte identical `.vetting` envelopes regardless of async completion order.
4. **Empty-Evidence Short-Circuit:** If `.evidence.active_cases` is empty, `vet` attaches an empty `.vetting` record (`cases: {}`, `vetted_cases: []`, `contested_cases: []`) and exits `0` immediately with zero model calls and without requiring provider credentials when `.docket` or `.evidence` was pre-populated empty.
5. **All-Vetted Trial Elimination in `audit` Cascades:** When `vet` clears every active case (`contested_cases` is empty), downstream `audit` schedules zero `audit` model trials and folds `vetted_cases` directly into `.verdict` per [`audit.md` §3](audit.md#data-plane--adjudication-invariants) (yielding a passing `.verdict` whenever `vet` clearance gates are at least as strict as `--audit-threshold`).

---

## 4. Process & Domain Logic (`core`)

1. **Prerequisite Verification & Empty-Evidence Early Exit:**  
   Verifies that `.intake`, `.discovery`, and `.evidence` are present and that static canon validation succeeded (`.validation.has_errors` is `false`). If `.evidence.active_cases` is empty, attaches an empty `.vetting` record and returns immediately with zero model calls.
2. **Admitted Exhibit & Statutory Reference Assembly:**  
   For each canon on `.evidence.active_cases`, projects strictly its `"admitted"` exhibits from `.evidence.exhibits[canon_path]`, formats admitted file exhibits with 1-based target-file line coordinates and the shared diff head-context budget alongside admitted filing metadata planes per [`../exhibits.md` §2–§5](../exhibits.md#2-diff-exhibit-head-context-budget), and injects static frontmatter `references:` from the workspace snapshot.
3. **Discriminative `Noul` Prima Facie Merits Vetting (`Discriminator` Required):**  
   Evaluates retained cases concurrently up to `--vet-concurrency` (profile default per [`../providers.md` §4](../providers.md#4-decisionbudgetprofile--per-profile-execution-defaults)) using the stage's projected model specifier (resolved from `caseload.config.nodes.vet` at the composition boundary)—which strictly requires a `Discriminator` model ([`../providers.md` §2–§3](../providers.md#2-canonical-providermodel-grammar--protocol-bound-capabilities))—over the shared pooled provider transport ([`../transport.md`](../transport.md)), emitting `ProviderRetry`, incremental per-case `StageProgress`, and per-call `ModelCall` telemetry as cases finish, and aggregating token accounting into `StageFinish` telemetry. Each case's retained admitted exhibits and statute are evaluated over a shared KV-cached `state` prefix via two focused binary `Noul` families with zero output tokens:
   1. **Direct Compliance (`compliant`):** Assesses whether the retained admitted exhibits directly satisfy the canon's Normative Invariant (`What`) on the merits without applying `Exception` clauses.
   2. **Evidence Sufficiency (`evidence_sufficient`):** Emitted at **whole-slice granularity only** during initial slice vetting (omitted during context-enriched re-vetting) as a strictly affirmative satisfaction `Noul` assessing whether the evidence currently shown in `state` is sufficient to determine compliance with the canon without needing additional surrounding code, full file contents, or other files.
   - **Initial-Slice Routing:** Each initial slice is classified in strict priority order:
     1. **Priority 1 (Selective context-enriched re-vet promotion):** `evidence_sufficient_score < evidence_sufficient_threshold` **and** context-enriched re-vetting can add context (diff filing or multi-slice case) $\implies$ **Promote to context-enriched re-vetting** regardless of initial `direct_score` (stabilizing information-starved borderline slices across trials and closing diff-keyhole false negatives).
     2. **Priority 2 (Initial direct merits clearance):** (`evidence_sufficient_score >= evidence_sufficient_threshold` **or** context-enriched re-vetting cannot add context) **and** `direct_score >= --vet-threshold` across whole-slice, per-file, and per-span scores $\implies$ **Vetted (initial)**; skip context-enriched re-vetting.
     3. **Priority 3 (Initial contest escalation):** Otherwise $\implies$ **Contested (initial)**; skip context-enriched re-vetting and bind straight over to `audit`.
     A case classifies as `"vetted"` iff every evaluated slice clears in initial slice vetting or clears via selective context-enriched re-vetting.
   - **Selective Context-Enriched Re-Vetting (Same DAG Node):** When one or more initial slices route to Priority 1, `vet` executes a single context-enriched re-vetting evaluation for that case without leaving the `vet` stage:
     - **Single-Slice Snapshot Guard:** On non-diff snapshot filings that already fit in a single initial slice, context-enriched re-vetting cannot add context and is never invoked.
     - **Enriched `state` Assembly:** Reuses the unbounded full-file post-patch diff-merge and `--workspace-state base` overlay contract in [`../exhibits.md` §2–§3](../exhibits.md#2-diff-exhibit-head-context-budget) to materialize complete post-patch file contents with `+`/`-` diff hunks preserved for the case's target exhibits, unified with full `references:` and filing metadata into a single focused slice.
     - **Re-Vet Evaluation & Fail-Closed Overflow:** Evaluates `compliant` at whole-slice and per-file granularity, omitting `evidence_sufficient` (preventing further re-vet cycles) and per-span `Noul`s (initial vetting already localized `contested_spans`). If the unified slice clears (`vetting_score >= --vet-threshold`), the case classifies as `"vetted"` with `revet_outcome: "cleared"`. If re-vetting does not clear, the case remains `"contested"` with `revet_outcome: "remained_contested"`, preserving localized `contested_exhibits` and `contested_spans`. If the unified re-vet `state` exceeds the active model's discriminative budget ceiling or returns a context-limit `HTTP 400`, `vet` fails closed to `"contested"` with `revet_outcome: "skipped_budget_exceeded"`.
   - **Pan-Source Topological Span Segmentation & Lexical Fences:** Before packing discriminative `state` slices, `vet` segments each untruncated file exhibit into bounded topological spans with optional lexical span fences per [`../exhibits.md` §4](../exhibits.md#4-1-based-line-coordinates-span-tiling--strategy-d-skeletons).
   - **Single-Pass Parallel `Noul` Batching & Adaptive Span Fallback:** Against each context-budgeted initial `state` slice governed by the active model's `DecisionBudgetProfile` ([`../providers.md` §4](../providers.md#4-decisionbudgetprofile--per-profile-execution-defaults)), `vet` packs `compliant` for the whole slice, each file, and each span, plus whole-slice `evidence_sufficient` (`(1 + files) + 1 + spans` `Noul`s, skipping redundant per-span targets for single-span files where the per-file target already covers the entire exhibit) in a **single** forward pass. Whenever including per-span `Noul`s would exceed the active model's single-batch discriminative budget, `vet` automatically falls back to **unfenced file-level vetting** (`(1 + files) + 1` `Noul`s, omitting `contested_spans` while preserving file-level `contested_exhibits` pruning).
   - **Conservative Cross-Slice Scoring & 3-Tier Fail-Safe Fallback:** Across slices and hierarchy levels, `vet` records the conjunctive minimum direct-compliance score (`vetting_score = min` across whole-slice, per-file, and per-span `compliant` scores) and conjunctive minimum initial evidence-sufficiency score (`evidence_sufficient_score = min` across initial slices). When a slice does not clear as a whole, `vet` applies the 3-tier fail-safe localization fallback:
     1. A file has **≥ 1 hot span** (`span_direct < threshold`) → record those spans in `contested_spans` (with `score = span_direct`) and include the file path in the contested file set.
     2. A file is contested (`file_direct < threshold`) with **0 hot spans** → retain the full file in the contested file set with no span narrowing for that file.
     3. The whole slice is contested with **0 contested files/spans** (e.g., holistic/omission canons) → fall back to the full contested slice with no file/span narrowing for that slice.
   - When a proper subset of retained file exhibits is contested, `vet` records their stably sorted paths in `contested_exhibits` (omitting `contested_exhibits` when `"vetted"` or when every sliceable retained file remains contested). If an individual initial exhibit or reference set still exceeds the discriminative token ceiling (`HTTP 400`, which fails fast on Attempt 1 without spending retries), the case deterministically classifies as `"contested"` (`vetting_score: 0.0`, omitting `evidence_sufficient_score`, `revet_outcome`, `exhibit_scores`, `contested_exhibits`, and `contested_spans`) so it binds over to long-context generative `audit` without aborting vetting of sibling cases.
4. **Deterministic Threshold Classification:**  
   The domain engine normalizes `vetting_score` and all optional vetting scores into `[0.0, 1.0]`, assigns `vetting_status: "vetted"` iff every evaluated slice clears via initial slice vetting or selective context-enriched re-vetting (and `"contested"` otherwise), records clearance and re-vet (`revet_outcome`) provenance in `vetting_summary`, and partitions canon paths into lexicographically sorted `vetted_cases` and `contested_cases`.

---

## 5. Driving Adapter: CLI

The CLI exposes `vet` as a fast pre-flight compliance gate (analogous to `go vet` / `cargo vet`) that developers, pre-push hooks, and AI coding agents can run on zero-output-token discriminative models before optionally escalating contested cases to `canon-clerk audit`:

```bash
# 1. Fast pre-flight compliance check (0 output tokens; defaults to google:gemini-decision-2):
git diff origin/main | canon-clerk vet --diff -

# 2. Vet explicit target paths or newline-delimited stdin paths:
canon-clerk vet src/cli src/vet
git diff origin/main --name-only | canon-clerk vet -

# 3. Chain vet into audit only when contested cases require remediation & line annotations:
git diff origin/main | canon-clerk vet --diff - --output-caseload caseload.json \
  || canon-clerk audit --caseload caseload.json

# 4. Run discriminative closure solely on TypeSafe Jev (requires only TYPESAFE_API_KEY):
git diff origin/main | canon-clerk vet --diff - --format compact --provider typesafe
```

### Missing Input Source & Case-or-Controversy Guard
`canon-clerk vet` requires an underlying filing (positional `TARGETS`, `-`, `--diff <PATH|->`, `--all-targets`, pull request metadata flags, or `--caseload <PATH|->` with `.intake` populated). Naked or abstract canon-only invocations fail fast with exit code `2` (Usage Error) and actionable guidance:
```text
error: No filing source provided for `vet`.
  Hint: Pipe a diff via standard input ('--diff -'), specify target paths ('src/...', '-', '--all-targets'),
        or pass an upstream caseload ('--caseload <PATH|->') with '.intake' populated.
```
Conversely, when an explicitly designated stream yields zero changes, `discover` matches zero candidate canons, `docket` opens zero colorable cases, or `admit` admits zero exhibits, the pipeline cleanly short-circuits with exit code `0`.

### CLI Flags & Environment
- `TARGETS` / `-` (Positional): Target file paths, directories, globs, or `-` to read newline-delimited target paths from standard input.
- **Shared Filing Source & Metadata Controls:** Accepts the shared filing source and metadata flags defined in [`intake.md` §5](intake.md#5-driving-adapter-cli).
- **Shared Canon Selection Controls:** Accepts the shared canon selection scope flags defined in [`discover.md` §5](discover.md#5-driving-adapter-cli) (evaluated against the underlying filing).
- `--vet-threshold <FLOAT>` (fallback env: `CANON_CLERK_VET_THRESHOLD`; config key: `nodes.vet.threshold`): Prima facie compliance threshold in `[0.0, 1.0]` (asymmetric high-confidence default). Ambiguous unqualified `--threshold` and out-of-closure `--audit-*` or `--apprise-*` flags are rejected with exit code `2` and guidance pointing to `--vet-*`, `--admit-*`, and `--docket-*`.
- `--vet-concurrency <COUNT>` (`CANON_CLERK_VET_CONCURRENCY`; config key: `nodes.vet.concurrency`): Positive integer (`>= 1`) bounding concurrent in-flight per-case vetting calls (profile defaults and cascade in [`../providers.md` §4](../providers.md#4-decisionbudgetprofile--per-profile-execution-defaults)).
- `--admit-threshold <FLOAT>` (`CANON_CLERK_ADMIT_THRESHOLD`), `--admit-concurrency <COUNT>` (`CANON_CLERK_ADMIT_CONCURRENCY`), `--admit-model <PROVIDER:MODEL>` (`CANON_CLERK_ADMIT_MODEL`): Upstream micro evidentiary admissibility options accepted transitively.
- `--docket-threshold <FLOAT>` (`CANON_CLERK_DOCKET_THRESHOLD`), `--docket-batch-size <COUNT>` (`CANON_CLERK_DOCKET_BATCH_SIZE`), `--docket-concurrency <COUNT>` (`CANON_CLERK_DOCKET_CONCURRENCY`), `--docket-model <PROVIDER:MODEL>` (`CANON_CLERK_DOCKET_MODEL`): Upstream macro jurisdiction triage options accepted transitively.
- **Shared Provider, Model, Credential, Endpoint & Thinking Controls:** Accepts `--vet-model` and shared provider/credential/endpoint/thinking overrides per [`../providers.md` §5](../providers.md#5-shared-provider-credential-endpoint--thinking-controls) (resolved JIT and verified strictly across `docket`, `admit`, and `vet` so `--provider local` executes offline with zero API keys and `--provider typesafe` executes with `TYPESAFE_API_KEY` alone).
- **Shared Transport Controls:** Accepts `--timeout`, `--max-retries`, and `--max-backoff-ms` per [`../transport.md` §6](../transport.md#6-out-of-band-telemetry--cli-transport-controls).
- **Shared Diff Head-Context Control:** Accepts `--diff-head-lines <LINES>` (`CANON_CLERK_DIFF_HEAD_LINES`; config key: `defaults.diffHeadLines`; `0` disables) per [`../exhibits.md` §2](../exhibits.md#2-diff-exhibit-head-context-budget).
- `-v` / `--verbose` (`CANON_CLERK_VERBOSE`), `--log-file <PATH>` (`CANON_CLERK_LOG_FILE`): Global diagnostic progress and structured JSONL telemetry stream options; in `--format stylish`, `-v` additionally expands prima facie compliant (`[vetted]`) per-case detail blocks on `stdout`.
- `--format <stylish|json|compact>`: Output presentation format (default: `stylish`).
- `--sort <canon|score-asc|score-desc>`: Terminal presentation ordering for `stylish` and `compact` outputs (default: `canon`). `score-asc` and `score-desc` order cases by `vetting_score` (`f64::total_cmp`), tie-broken deterministically by `canon_path`, while preserving file/line order for nested `contested_spans`; `--format json` and `--output-caseload` remain strictly canonical.
- `--caseload <PATH|->`: Ingests upstream `Caseload` JSON from file or `-` for standard input.
- `--output-caseload <PATH>`: Writes cumulative `Caseload` JSON to disk independently of terminal `stdout` on both `vetted` (`0`) and `contested` (`1`) outcomes.
- `--json`: Emits enriched `Caseload` JSON to `stdout` (equivalent to `--format json`).

### CLI Output Modes
- **`stylish` (Default):** Renders the **Pipeline Funnel Receipt** ([`../scheduling.md` §6](../scheduling.md#6-the-pipeline-funnel-provenance-contract-terminal-receipts)) followed by the Vetting Gate summary banner (`PASS` when all cases are `vetted`, `CONTESTED` when one or more cases require `audit`, with aggregate `vetted`/`contested` counts). By default, per-case `vetting_summary` detail blocks are listed **strictly for `contested` cases** (ordered per `--sort`)—accompanied by indented localized span pointers (`<path>:L<start>..L<end> (<score>)`) in file/line order whenever `contested_spans` is populated—omitting `[vetted]` per-case blocks unless `-v` (`--verbose` / `CANON_CLERK_VERBOSE`) is active.
- **`compact`:** Emits unadorned tab-separated `<canon>\tcontested\t<score>\t<summary>\t<spans>` diagnostic records ordered per `--sort` (defaulting to deterministic lexicographical order by `canon_path`) strictly for `contested` cases—where `<spans>` is a comma-separated list of deterministic `<path>:L<start>..L<end>` coordinates (or `-` when unnarrowed)—omitting `vetted` cases (exiting `0` with empty `stdout` when all cases are prima facie compliant).
- **`json` / `--json`:** Emits the complete cumulative `Caseload` JSON envelope containing the full `.vetting` container (`vetted_cases`, `contested_cases`, and all per-case `cases` assessments including `contested_spans`).

### CLI Exit Codes
- **0:** All active cases are prima facie compliant (`contested_cases` is empty), or 0 active cases remain after clean upstream short-circuits (0 changes, 0 candidate canons, empty docket, or 0 admitted exhibits).
- **1:** One or more active cases are `contested` (`vetting_score < --vet-threshold`, requiring `canon-clerk audit` for substantive adjudication), candidate canon static validation failure (`validation.has_errors` is `true`, evaluated before checking credentials), or local workspace I/O runtime error.
- **2:** Usage error, missing filing source or Case-or-Controversy guard violation, invalid or out-of-range threshold/concurrency/batch flags, invalid `--max-retries` / `--max-backoff-ms`, invalid `<provider>:<model>` specifier, rejected unqualified or out-of-closure `--audit-*` / `--apprise-*` flag, conflicting `stdin` operands, missing closure API credentials, or model provider error.
