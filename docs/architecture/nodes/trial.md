# Discriminative Judgement & Localization (`trial`)

**Status:** Authoritative Architectural Standard  
**Core Domain Engine:** Caseload Domain Engine  
**Driving Adapter:** CLI (`trial`)

---

## 1. Domain Concept & Role (`core`)

`trial` performs **Discriminative Judgement & Annotation Localization** between prima facie compliance vetting (`vet`) and generative judicial adjudication (`audit`). In the court clerkship taxonomy, it represents the fast discriminative fact-finding stage that separates high-confidence false alarms (`cleared`), confirmed localized violations (`failed`), and genuinely ambiguous or exception-heavy disputes (`escalated`)—leaving generative `audit` strictly for exegesis, remediation prose, and substantive exception adjudication.

- **Stage Name:** `trial` (Caseload namespace `.trial`)
- **Court Clerkship Role:** Discriminative judgement and tight line-anchor localization over `vet`-contested cases, plus direct passthrough of `dismiss`-escalated cases as the single canonical manifest feeding `audit`.
- **Metric Pair:** `compliant_score` (affirmative compliance probability in `[0.0, 1.0]`), `violates_score` (affirmative violation probability in `[0.0, 1.0]`), `disposition` (`"cleared"`, `"failed"`, or `"escalated"`), optional `escalation_reason`, stably sorted localization `anchors`, and `trial_summary` (deterministic score and routing provenance).
- **Core Question:** *"For each `vet`-contested case, do the retained contested exhibits affirmatively comply (`cleared`), affirmatively violate with localized line anchors (`failed`), or remain ambiguous/dual-activated (`escalated`) for full generative adjudication in `audit`?"*

---

## 2. Dependencies & Prerequisites (`core`)

```mermaid
flowchart LR
    subgraph Inputs["Inputs"]
        Vet["vet (or --caseload)<br/><code>.vetting</code> &amp; <code>.dismissal</code>"]
        Params["Stage Flags<br/><i>(--trial-clear-threshold, --trial-fail-threshold,<br/>--trial-concurrency, --vet-threshold, --admit-threshold,<br/>--docket-threshold, --provider, --trial-model, ...)</i>"]
    end

    Vet --> Trial["trial<br/><b>(Current Node)</b><br/><code>.trial</code>"]
    Params --> Trial

    Trial --> Audit["audit (Judicial Adjudication)<br/><i>(Failed [Exegesis-First] &amp; Escalated [Full])</i><br/><code>.verdict</code>"]
    Trial -. "standalone CLI (all cleared)" .-> ClearedGate["All-Clear Gate<br/><i>(0 failed, 0 escalated, Exit 0)</i>"]
    Trial -. "standalone CLI (≥1 failed or escalated)" .-> ActionGate["Action / Audit Gate<br/><i>(Localized failures or escalations, Exit 1)</i>"]
    Trial -. "0 contested &amp; 0 escalated" .-> ZeroCases["Fast Exit (0 Trial Cases)<br/><i>(Exit 0, prunes audit calls)</i>"]
    Trial -. "missing filing" .-> UsageError["Usage Error<br/><i>(Case-or-Controversy guard, Exit 2)</i>"]

    style Trial fill:#1f6feb,stroke:#58a6ff,stroke-width:2px,color:#fff
    style ClearedGate stroke-dasharray: 5 5
    style ActionGate stroke-dasharray: 5 5
    style ZeroCases stroke-dasharray: 5 5
    style UsageError stroke-dasharray: 5 5
```

- **Direct Prerequisites:**
  - `vet` (contested cases and exhibits in `caseload.vetting`) and `dismiss` (escalated cases and exhibits in `caseload.dismissal`, when present).
  - `configure` ([Environment Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track): resolved closure node bindings in `caseload.config.nodes` and verified provider credentials, evaluated JIT only when `vet`-contested cases require discriminative evaluation).
- **Transitive Prerequisites:** `intake`, `discover`, `validate`, `docket`, `admit`, `dismiss`, `vet`.
- **The Case or Controversy Invariant:** As an [Adjudication Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) stage, `trial` evaluates compliance *as applied to a concrete filing*. Naked invocations or canon-only invocations lacking an underlying filing (`caseload.intake`) fail fast with exit code `2`.
- **Pruned from Execution:** [Survey Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Inventory Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Diagnostic Leaf](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Advisory Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), and downstream `audit`.

---

## 3. Caseload Contribution & Data Plane Constraints

### Caseload Delta
`trial` populates the `.trial` namespace on the cumulative `Caseload` envelope as the **single canonical manifest feeding `audit`**:

- **Per-Case Trial Assessments (`cases`):** A deterministic RFC 8259 JSON object keyed by canon identifier (`canon_path`) across the union of `.vetting.contested_cases` and `.dismissal.escalated_cases`. Primary attributes sit flat at the top level of each case object:
  - `trial_summary`: Deterministic score summary and routing provenance string.
  - `disposition`: Closed enum token (`"cleared"`, `"failed"`, or `"escalated"`).
  - `origin`: Closed enum token recording upstream entry source (`"vet_contested"`, `"dismiss_escalated"`, or `"both"` when a multi-file case had both `dismiss`-escalated and `vet`-contested exhibits).
  - `escalation_reason`: Optional closed enum token emitted strictly when `disposition == "escalated"` (`"unsanctioned_exception"`, `"ambiguous_midband"`, `"dual_activation"`, `"oversized_fallback"`, or `"non_localized_midband"`); omitted otherwise. Note that `disposition == "escalated"` does **not** imply `dismiss_escalated` origin—mid-band, dual-activated, or oversized `vet_contested` cases also route to `"escalated"`.
  - `compliant_score`: Optional continuous affirmative compliance probability in `[0.0, 1.0]` (omitted on direct `dismiss_escalated` passthroughs and oversized fail-closed escalations).
  - `violates_score`: Optional continuous affirmative violation probability in `[0.0, 1.0]` (omitted on direct `dismiss_escalated` passthroughs and oversized fail-closed escalations).
  - `anchors`: Stably sorted, deduplicated list of localized violation anchor records `{ path, start_line, end_line, violation_score }` ordered by `(path, start_line, end_line)` using 1-based post-image target-file line coordinates (`start_line >= 1`, `end_line >= start_line`, `violation_score = span_violates_score`) per [`../exhibits.md` §4](../exhibits.md#4-1-based-line-coordinates-span-tiling--structural-breadcrumb-skeletons). Populated on localized `"failed"` cases; omitted when empty (including `dismiss_escalated` passthroughs, `"cleared"` cases, and non-localized metadata/cross-file canons).
- **Case Partition Lists (stably sorted, deduplicated):**
  - `cleared_cases`: Canon identifiers with `disposition == "cleared"`. Carried forward into `.verdict` deterministically without invoking `audit`'s model.
  - `failed_cases`: Canon identifiers with `disposition == "failed"`. Forwarded into `audit` in **exegesis-first** mode with pre-localized `anchors`.
  - `escalated_cases`: Canon identifiers with `disposition == "escalated"`. Forwarded into `audit` for full substantive generative adjudication.
- **Effective Thresholds (`clear_threshold`, `fail_threshold`):** Optional normalized `[0.0, 1.0]` thresholds applied during dual-noul routing, persisted so offline consumers such as `report` and calibration sweeps faithfully reproduce all routing gates.

### Data Plane & Domain Short-Circuit Invariants
1. **Single Canonical Handoff into `audit`:** There is no bypass around `trial`. Both `.dismissal.escalated_cases` and `.vetting.contested_cases` flow through `.trial` so `audit` consumes strictly `.trial` (alongside `.vetting.vetted_cases` carry-forward) without unioning upstream namespaces.
2. **Direct Passthrough for `dismiss.escalated` Cases:** Cases arriving exclusively from `.dismissal.escalated_cases` are ingested directly into `.trial` with `disposition: "escalated"`, `origin: "dismiss_escalated"`, `escalation_reason: "unsanctioned_exception"`, and empty `anchors`—spending zero `trial` model calls and avoiding sub-span truncation of the whole-file/module-role context `audit` needs to evaluate exception claims. When a multi-file case appears in both `.dismissal.escalated_cases` and `.vetting.contested_cases`, `trial` evaluates the `vet`-contested exhibits while ensuring the case never clears past `audit` (escalating or failing with merged context so `dismiss`-escalated exhibits are never silently dropped).
3. **Admitted-Only Zero-Leakage Isolation & Reference Grounding:** For `vet`-contested cases, `trial` evaluates strictly surviving un-cleared admitted exhibits (honoring `.vetting.cases[canon].contested_exhibits` when present) alongside `<scope>/` `references:` (applying the fail-closed `--workspace-state base` overlay per [`../exhibits.md` §3](../exhibits.md#3-workspace-state--in-memory-patch-overlay)) and admitted filing metadata planes. Excluded exhibits never enter `trial` prompts.
4. **Completion-Order-Independent Deterministic Folding:** Concurrent per-case `trial` evaluations fold into lexicographically ordered `cases`, stably sorted `cleared_cases` / `failed_cases` / `escalated_cases`, and stably sorted `anchors` ordered by `(path, start_line, end_line)`.
5. **Empty-Input & All-Cleared Short-Circuits:**
   - If neither `.vetting.contested_cases` nor `.dismissal.escalated_cases` contains any cases, `trial` attaches an empty `.trial` record and exits `0` immediately with zero model calls.
   - If all `trial` cases are `"cleared"` (`failed_cases` and `escalated_cases` are both empty), downstream `audit` schedules zero `audit` model calls and folds `.vetting.vetted_cases` and `.trial.cleared_cases` directly into `.verdict`.

---

## 4. Process & Domain Logic (`core`)

1. **Prerequisite Verification & Passthrough Partitioning:**  
   Verifies that `.intake`, `.discovery`, `.evidence`, and `.vetting` are present and that static canon validation succeeded (`.validation.has_errors` is `false`). Collects `.dismissal.escalated_cases` (when `.dismissal` is present) and `.vetting.contested_cases`. Pure `dismiss_escalated` cases emit directly into `.trial` as `disposition: "escalated"` (`escalation_reason: "unsanctioned_exception"`) with zero model calls.
2. **Language-Agnostic Sub-Span Localization (Precedent & Justification):**  
   Because Canon Clerk governs polyglot repositories spanning programming languages, Markdown living specs, YAML/TOML configurations, and shell scripts without language-specific AST parsers, `trial` applies a universal two-tier layout tiler anchored to 1-based post-image line coordinates ([`../exhibits.md` §4](../exhibits.md#4-1-based-line-coordinates-span-tiling--structural-breadcrumb-skeletons)):
   - **Universal Layout & Diff-Block Tiling:** Partitions each contested file exhibit along contiguous `+`/`-` diff change blocks, blank lines, and line-number gaps, applying a universal preamble glue rule that attaches leading comment/annotation lines (`//`, `#`, `/*`, `*`, `--`, `@`, `#[`) to the block immediately below.
   - **Dense-Block Overlapping Sub-Windows & Lexical Fences:** Subdivides dense blocks exceeding the layout ceiling into overlapping sub-windows delimited with `[SPAN S#]` lexical fences so a single shared-prefix discriminative forward pass scores both whole-case and per-span nouls down to tight multi-line anchors.
   - **Non-Localized Canons:** Metadata-only canons (`pr_title`, `pr_body`, `commit_messages`, `linked_issues`) and cross-file relational invariants without localized file spans evaluate at whole-case granularity with empty `anchors`.
3. **Affirmative-Polarity Dual-Noul Judgement (`Discriminator` Required):**  
   Grounded in affirmative psychometric item-wording calibration (Schriesheim & Hill, 1981) and Google Gemini Prompt Design Strategies, `trial` evaluates **two affirmative-polarity nouls** concurrently up to `--trial-concurrency` over the shared pooled provider transport ([`../transport.md`](../transport.md)) within the active model's `DecisionBudgetProfile` ([`../providers.md` §4](../providers.md#4-decisionbudgetprofile--per-profile-execution-defaults)):
   - **Whole-Case `compliant`:** Affirmatively assesses whether the contested exhibits comply with the Governing Canon Statute on the merits.
   - **Whole-Case `violates`:** Affirmatively assesses whether the contested exhibits violate the Governing Canon Statute.
   - **Per-Span `span_violates:<span_id>`:** Affirmatively assesses whether each fenced sub-span contains a concrete violation of the Governing Canon Statute (omitted when a file has no tileable spans or when per-span nouls would exceed the active model's single-batch discriminative budget, in which case `trial` falls back cleanly to whole-case dual-noul evaluation).
4. **Positive-Polarity Dual-Threshold Routing & Fail-Closed Overflow:**  
   Routing checks affirmative activation against `--trial-clear-threshold` and `--trial-fail-threshold` (defined as single-source conservative defaults in the core/pipeline crate):
   - **`cleared`:** `compliant_score >= clear_threshold` **and** `violates_score` does **not** meet `fail_threshold` (and the case has no `dismiss_escalated` origin).
   - **`failed`:** `violates_score >= fail_threshold` **and** `compliant_score` does **not** meet `clear_threshold`. Localized spans whose `span_violates` score meets `fail_threshold` (or the highest-scoring localized span when whole-case `violates` activates above threshold) are recorded in `anchors` in canonical `(path, start_line, end_line)` order.
   - **`escalated`:** Neither threshold activates (`"ambiguous_midband"` / `"non_localized_midband"`), both thresholds activate simultaneously (`"dual_activation"`), the case carries `dismiss_escalated` origin alongside non-failing `vet` exhibits (`"unsanctioned_exception"`), or the exhibit slice exceeds the discriminative context ceiling (`HTTP 400`, failing fast on Attempt 1 to `"oversized_fallback"`).

---

## 5. Driving Adapter: CLI

The CLI exposes `trial` as a fast discriminative judgement and localization gate between `vet` and `audit`:

```bash
# 1. Fast discriminative judgement & line-anchor localization on an in-flight diff:
git diff origin/main | canon-clerk trial --diff -

# 2. Chain trial into audit only when failures require exegesis or escalations require full adjudication:
git diff origin/main | canon-clerk trial --diff - --output-caseload caseload.json \
  || canon-clerk audit --caseload caseload.json

# 3. Execute trial against an upstream vetted Caseload and emit canonical JSON:
canon-clerk trial --caseload caseload-vet.json --json
```

### Missing Input Source & Case-or-Controversy Guard
`canon-clerk trial` requires an underlying filing (positional `TARGETS`, `-`, `--diff <PATH|->`, `--all-targets`, pull request metadata flags, or `--caseload <PATH|->` with `.intake` populated). Naked or abstract canon-only invocations fail fast with exit code `2` (Usage Error) and actionable remediation guidance.

### CLI Flags & Environment
- `TARGETS` / `-` (Positional): Target file paths, directories, globs, or `-` to read newline-delimited target paths from standard input.
- **Shared Filing Source & Metadata Controls:** Accepts the shared filing source and metadata flags defined in [`intake.md` §5](intake.md#5-driving-adapter-cli).
- **Shared Canon Selection Controls:** Accepts the shared canon selection scope flags defined in [`discover.md` §5](discover.md#5-driving-adapter-cli).
- `--trial-clear-threshold <FLOAT>` (fallback env: `CANON_CLERK_TRIAL_CLEAR_THRESHOLD`; config key: `nodes.trial.clearThreshold`): Affirmative compliance threshold in `[0.0, 1.0]` for clearing `vet`-contested false alarms.
- `--trial-fail-threshold <FLOAT>` (fallback env: `CANON_CLERK_TRIAL_FAIL_THRESHOLD`; config key: `nodes.trial.failThreshold`): Affirmative violation threshold in `[0.0, 1.0]` for confirming violations and localizing anchors.
- `--trial-concurrency <COUNT>` (`CANON_CLERK_TRIAL_CONCURRENCY`; config key: `nodes.trial.concurrency`): Positive integer (`>= 1`) bounding concurrent in-flight per-case trial calls (profile defaults and cascade in [`../providers.md` §4](../providers.md#4-decisionbudgetprofile--per-profile-execution-defaults)).
- **Transitive Upstream Stage Controls:** Accepts `--vet-*`, `--dismiss-*`, `--admit-*`, `--docket-*`, and `--classify-*` flags transitively; rejects unqualified `--threshold` and out-of-closure `--audit-*` / `--apprise-*` flags with exit code `2`.
- **Shared Provider, Model, Credential, Endpoint & Thinking Controls:** Accepts `--trial-model` (`CANON_CLERK_TRIAL_MODEL`) and shared provider/credential/endpoint/thinking overrides per [`../providers.md` §5](../providers.md#5-shared-provider-credential-endpoint--thinking-controls) (`Discriminator` required on `trial`).
- **Shared Transport & Diff Head-Context Controls:** Accepts `--timeout`, `--max-retries`, `--max-backoff-ms` per [`../transport.md` §6](../transport.md#6-out-of-band-telemetry--cli-transport-controls) and `--diff-head-lines` per [`../exhibits.md` §2](../exhibits.md#2-diff-exhibit-head-context-budget).
- `--format <stylish|json|compact>`, `--sort <canon|score-asc|score-desc>`, `--caseload <PATH|->`, `--output-caseload <PATH>`, `--json`, `-v`/`--verbose`, `--log-file <PATH>`.

### CLI Output Modes
- **`stylish` (Default):** Renders the **Pipeline Funnel Receipt** ([`../scheduling.md` §6](../scheduling.md#6-the-pipeline-funnel-provenance-contract-terminal-receipts)) followed by the Trial Gate summary banner (`PASS` when all cases are `cleared`, `ACTION REQUIRED` when `failed` or `escalated` cases remain, with aggregate `cleared` / `failed` / `escalated` counts). By default, per-case detail blocks render for `[failed]` (with indented `<path>:L<start>..L<end> (<score>)` anchor pointers) and `[escalated]` cases, omitting `[cleared]` detail blocks unless `-v` is active.
- **`compact`:** Emits unadorned tab-separated `<canon>\t<disposition>\t<violates>\t<compliant>\t<anchors>\t<summary>` records ordered per `--sort` strictly for `failed` and `escalated` cases (emitting empty `stdout` and exiting `0` when all cases are `cleared`).
- **`json` / `--json`:** Emits the complete cumulative `Caseload` JSON envelope containing `.trial` on `stdout`, keeping all diagnostics on `stderr`.

### CLI Exit Codes
- **0:** All active cases are `cleared` (`failed_cases` and `escalated_cases` are both empty), or 0 active cases remain after clean upstream short-circuits.
- **1:** One or more cases are `failed` (confirmed violation with localized anchors) or `escalated` (unresolved, requiring `canon-clerk audit`), candidate canon static validation failure (`validation.has_errors` is `true`), or local workspace I/O runtime error.
- **2:** Usage error, missing filing source or Case-or-Controversy guard violation, invalid or out-of-range threshold/concurrency flags, invalid `<provider>:<model>` specifier, rejected out-of-closure flags, conflicting `stdin` operands, missing closure API credentials, or model provider error.
