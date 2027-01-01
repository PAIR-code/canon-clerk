# Pre-Trial Procedural Dismissal & Exemption Screening (`dismiss`)

**Status:** Authoritative Architectural Standard  
**Core Domain Engine:** Caseload Domain Engine  
**Driving Adapter:** CLI (`dismiss`)

---

## 1. Domain Concept & Role (`core`)

`dismiss` performs **Pre-Trial Procedural Dismissal & Exemption Screening** on admitted exhibits before prima facie compliance vetting (`vet`). In the court clerkship taxonomy, it represents a pre-trial motion to dismiss and affirmative-defense exemption ruling: dropping exhibits and cases that do not belong on the merits docket (absent governed construct, diff-unaffected pre-existing code, or objectively evidenced declared `Exception` clauses) while escalating unsanctioned exception claims directly to substantive adjudication (`audit`) and retaining remaining exhibits for merits-only vetting (`vet`).

- **Imperative Verb:** `dismiss`
- **Court Clerkship Role:** Pre-trial procedural dismissal and exception screening on admitted exhibits.
- **Metric Family:** `construct_present_score` (positive-existence governed-construct presence in `[0.0, 1.0]`), optional `diff_triggered_score` (disjunctive maximum diff-affected score across atomic addition/modification, removal, and companion-obligation hypotheses in `[0.0, 1.0]`, emitted strictly on diff filings), `exception_claim_score` (disjunctive maximum exception-claim score across generic and per-clause claim hypotheses in `[0.0, 1.0]`), optional `exception_satisfied_score` (statute-aware per-clause maximum exception-satisfaction score in `[0.0, 1.0]`, emitted strictly when the canon declares `Exception` clauses), per-clause `exception_clauses` (`clause_index`, `claimed_score`, `satisfied_score`), and `dismissal_summary` (string rationale with disposition provenance).
- **Core Question:** *"For each admitted exhibit of an active case, should it be preemptively dismissed (`construct_absent`, `diff_unaffected`, or `sanctioned_exception`), escalated directly to substantive adjudication (`unsanctioned_exception`), or retained for prima facie merits vetting (`vet`)?"*

---

## 2. Dependencies & Prerequisites (`core`)

```mermaid
flowchart LR
    subgraph Inputs["Inputs"]
        Admit["admit (or --caseload)<br/><code>.evidence</code>"]
        Params["Stage Flags<br/><i>(--dismiss-concurrency, --admit-threshold,<br/>--docket-threshold, --provider, --dismiss-model,<br/>--admit-model, --docket-model)</i>"]
    end

    Admit --> Dismiss["dismiss<br/><b>(Current Node)</b><br/><code>.dismissal</code>"]
    Params --> Dismiss

    Dismiss --> Vet["vet (Prima Facie Vetting)<br/><i>(Retained Exhibits Only)</i><br/><code>.vetting</code>"]
    Dismiss --> Audit["audit (Judicial Adjudication)<br/><i>(Escalated Exhibits Bypass vet)</i><br/><code>.verdict</code>"]
    Dismiss -. "standalone CLI" .-> DismissReport["Dismissal Manifest<br/><i>(Dismissed / Retained / Escalated, Exit 0)</i>"]
    Dismiss -. "empty docket or zero admitted exhibits" .-> ZeroCases["Fast Exit (0 Active Cases)<br/><i>(Exit 0, prunes vet & audit)</i>"]
    Dismiss -. "missing filing" .-> UsageError["Usage Error<br/><i>(Case-or-Controversy guard, Exit 2)</i>"]

    style Dismiss fill:#1f6feb,stroke:#58a6ff,stroke-width:2px,color:#fff
    style DismissReport stroke-dasharray: 5 5
    style ZeroCases stroke-dasharray: 5 5
    style UsageError stroke-dasharray: 5 5
```

- **Direct Prerequisites:**
  - `admit` (admitted exhibits and trial-ready active cases in `caseload.evidence`).
  - `configure` ([Environment Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track): resolved closure node bindings in `caseload.config.nodes` and verified provider credentials, evaluated JIT only when active cases with admitted exhibits require dismissal screening).
- **Transitive Prerequisites:** `intake`, `discover`, `validate`, `docket`.
- **The Case or Controversy Invariant:** As an [Adjudication Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) stage, `dismiss` evaluates concrete admitted exhibits *as applied to a concrete filing*. Naked invocations or canon-only invocations lacking an underlying filing (`caseload.intake`) fail fast with exit code `2`.
- **Pruned from Execution:** [Survey Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), [Inventory Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), the [Diagnostic Leaf](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), the [Advisory Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), and downstream [Adjudication Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) stages.

---

## 3. Caseload Contribution & Data Plane Constraints

### Caseload Delta
`dismiss` populates the `.dismissal` namespace on the cumulative `Caseload` envelope with single-pass fail-closed dismissal and exception routing assessments across `.evidence.active_cases`:

- **Per-Case Dismissal Assessments (`cases`):** A deterministic RFC 8259 JSON object keyed by active canon identifier (`canon_path`). Each `CanonDismissalAssessment` records:
  - `dismissal_summary`: Deterministic score summary and disposition provenance.
  - `disposition`: Closed enum (`"dismissed"`, `"retained"`, or `"escalated"`):
    - `"dismissed"` when zero non-dismissed exhibits remain (the case is dropped from the funnel and does not enter `vet` or `audit`).
    - `"escalated"` when zero retained exhibits remain and one or more exhibits escalated as `"unsanctioned_exception"` (the case bypasses `vet` directly to `audit`).
    - `"retained"` when one or more exhibits remain for `vet` (even if sibling exhibits in the same case also escalated to `audit`).
  - `dismissal_reason`: Optional closed enum (`"construct_absent"`, `"diff_unaffected"`, `"sanctioned_exception"`) emitted when `disposition == "dismissed"`; omitted otherwise.
  - `matched_exception_clause`: Optional 1-based clause number emitted when `dismissal_reason == "sanctioned_exception"`; omitted otherwise.
  - Aggregate scores: optional `construct_present_score`, optional `diff_triggered_score` (diff filings only), optional `exception_claim_score`, optional `exception_satisfied_score` (canons declaring `>= 1` `Exception` clause only), and optional per-clause `exception_clauses` (`clause_index`, `claimed_score`, `satisfied_score`) — all omitted on oversized fail-closed retentions.
  - Per-file exhibit assessments (`exhibits`): Deterministic RFC 8259 JSON object keyed by admitted file exhibit path, persisting each exhibit's `disposition` (`"dismissed"`, `"retained"`, `"escalated"`), optional `dismissal_reason`, optional `matched_exception_clause`, and per-file scores (`construct_present_score`, optional `diff_triggered_score`, `exception_claim_score`, optional `exception_satisfied_score`, and optional per-clause `exception_clauses`).
  - Partitioned exhibit path lists (stably sorted, deduplicated, omitted when empty):
    - `dismissed_exhibits`: File exhibits dropped at `dismiss`.
    - `retained_exhibits`: File exhibits forwarded to `vet`.
    - `escalated_exhibits`: File exhibits bypassing `vet` straight to `audit`.
- **Case Partition Lists (stably sorted, deduplicated):**
  - `dismissed_cases`: Canon identifiers with `disposition == "dismissed"` (dropped from the funnel).
  - `retained_cases`: Canon identifiers with one or more exhibits (or metadata-only cases) proceeding to `vet`.
  - `escalated_cases`: Canon identifiers with one or more exhibits (or metadata-only cases) bypassing `vet` directly to `audit`. *(Note: a multi-file case with both retained and escalated exhibits appears in both `retained_cases` and `escalated_cases` so `vet` screens strictly its `retained_exhibits` while `audit` receives its `escalated_exhibits` unioned with any `vet`-contested exhibits.)*
- **Effective Thresholds (`construct_present_threshold`, `diff_triggered_threshold`, `exception_claim_threshold`, `exception_satisfied_threshold`):** Optional normalized `[0.0, 1.0]` thresholds applied during dismissal screening, persisted so offline consumers such as `report` and calibration sweeps faithfully reproduce all routing gates.

### Data Plane & Domain Short-Circuit Invariants
1. **Admitted-Only Zero-Leakage Isolation & Reference Grounding:** `dismiss` evaluates strictly `.evidence.active_cases` using only each case's `"admitted"` exhibits alongside workspace `references:` resolved within the canon's monorepo `<scope>/` (applying the fail-closed `--workspace-state base` overlay per [`../exhibits.md` §3](../exhibits.md#3-workspace-state--in-memory-patch-overlay)). Excluded exhibits (`"excluded"`) never enter `dismiss` prompts.
2. **Single-Pass Fail-Closed Discipline:** `dismiss` executes a single discriminative forward pass per context-budgeted slice with no context-enrichment re-fetch loop. Whenever a slice or exhibit exceeds the active model's discriminative token ceiling (`HTTP 400`, failing fast on Attempt 1), `dismiss` fails closed to `"retained"` (retaining all exhibits for `vet`/`audit`) rather than prematurely dropping a potentially violating case.
3. **Dropped Cases Stay Dropped:** Cases in `dismissed_cases` are preemptively dropped from the [Adjudication Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) funnel and are **not** passed to `vet` or folded forward into `.verdict.adjudications`. Full provenance remains in `.dismissal` and the Pipeline Funnel Receipt.
4. **Completion-Order-Independent Deterministic Folding:** Concurrent per-case `dismiss` calls fold into lexicographically ordered `cases` and `exhibits` maps and stably sorted partition lists (`dismissed_cases`, `retained_cases`, `escalated_cases`).
5. **Empty-Evidence & All-Dismissed Short-Circuits:**
   - If `.evidence.active_cases` is empty, `dismiss` attaches an empty `.dismissal` record and exits `0` immediately with zero model calls.
   - If every active case is dismissed (`retained_cases` and `escalated_cases` are both empty), downstream `vet` and `audit` short-circuit immediately with zero model calls and exit `0`.
   - If `retained_cases` is empty while `escalated_cases` is non-empty, downstream `vet` short-circuits with zero model calls and `audit` adjudicates strictly `escalated_cases`.

---

## 4. Process & Domain Logic (`core`)

1. **Prerequisite Verification & Empty-Evidence Early Exit:**  
   Verifies that `.intake`, `.discovery`, and `.evidence` are present and that static canon validation succeeded (`.validation.has_errors` is `false`). If `.evidence.active_cases` is empty, attaches an empty `.dismissal` record and returns immediately with zero model calls.
2. **Admitted Exhibit & Statutory Reference Assembly:**  
   For each canon on `.evidence.active_cases`, projects strictly its `"admitted"` exhibits from `.evidence.exhibits[canon_path]`, formats admitted file exhibits with 1-based target-file line coordinates and the shared diff head-context budget alongside admitted filing metadata planes per [`../exhibits.md` §2–§5](../exhibits.md#2-diff-exhibit-head-context-budget), and injects static frontmatter `references:` from the workspace snapshot.
3. **Discriminative `Noul` Dismissal & Exemption Screening (`Discriminator` Required):**  
   Evaluates active cases concurrently up to `--dismiss-concurrency` using the stage's projected `Discriminator` model (`caseload.config.nodes.dismiss`) over the shared pooled provider transport ([`../transport.md`](../transport.md)), packing whole-slice and per-file `Noul` families in a single forward pass (no per-span nouls, no `evidence_sufficient`):
   1. **Governed Construct Presence (`governed_construct_present`):** Positive-existence detector asking whether the canon's governed construct or trigger condition is present or touched in the target scope (`< construct_present_threshold` → `dismissed: construct_absent`).
   2. **Diff-Affected Construct Detectors (`construct_added_or_modified_by_diff`, `construct_removed_by_diff`, `companion_obligation_triggered_by_diff`, max-pooled into `diff_triggered_score`):** Emitted strictly on diff filings as atomic positive-existence detectors (with matching per-file `file_*:<path>` keys) in the same forward pass and folded deterministically as `diff_triggered_score = max(construct_added_or_modified_by_diff, construct_removed_by_diff, companion_obligation_triggered_by_diff)` (`< diff_triggered_threshold` → `dismissed: diff_unaffected`):
      - `construct_added_or_modified_by_diff`: Whether `+` lines add or modify the code, documentation, or subject matter governed by the canon (ignoring compliance).
      - `construct_removed_by_diff`: Whether `-` lines remove or delete a governed construct or required element.
      - `companion_obligation_triggered_by_diff`: Whether `+`/`-` lines change an antecedent that obligates a companion update elsewhere.
   3. **Generic Exception Claim Catch-All (`claims_exception`):** Always active (including for zero-exception canons) assessing whether the exhibits claim, invoke, or rely on *any* exception, exemption, or waiver to the Governing Canon Statute.
   4. **Per-Clause Exception Claim (`exception_claimed:{idx}`):** Emitted for each declared `Exception` clause (`0..k-1`), assessing whether the exhibits claim, invoke, or rely on Declared Exception `#(idx+1)`.
   5. **Per-Clause Exception Satisfaction (`exception_satisfied:{idx}`):** Emitted for each declared `Exception` clause (`0..k-1`), assessing whether every deviation from the Normative Invariant in the target scope is objectively and structurally satisfied by Declared Exception `#(idx+1)`.
   - **Per-Exhibit 3-Way Classification Precedence:**
     1. `construct_present_score < construct_present_threshold` $\implies$ **`dismissed` (`construct_absent`)**.
     2. `k >= 1` and `max_i(exception_satisfied:{i}) >= exception_satisfied_threshold` $\implies$ **`dismissed` (`sanctioned_exception`)** with 1-based `matched_exception_clause`.
     3. Diff filing and `diff_triggered_score < diff_triggered_threshold` $\implies$ **`dismissed` (`diff_unaffected`)**.
     4. Effective `exception_claim_score = max(claims_exception, max_i(exception_claimed:{i})) >= exception_claim_threshold` $\implies$ **`escalated` (`unsanctioned_exception`)**.
     5. Otherwise $\implies$ **`retained`** (proceeds to `vet`).
4. **Deterministic Partition Folding:**  
   Folds per-exhibit dispositions into `dismissed_exhibits`, `retained_exhibits`, and `escalated_exhibits`, derives each case's `disposition`, and populates stably sorted `dismissed_cases`, `retained_cases`, and `escalated_cases`.

---

## 5. Driving Adapter: CLI

The CLI exposes `dismiss` as an imperative subcommand:

```bash
# 1. Run telescoping pipeline stopping at dismiss from a unified diff on stdin:
git diff origin/main | canon-clerk dismiss --diff -

# 2. Screen explicit target paths or newline-delimited stdin paths:
canon-clerk dismiss src/cli src/vet
git diff origin/main --name-only | canon-clerk dismiss -

# 3. Execute dismissal screening against an upstream Caseload:
canon-clerk dismiss --caseload caseload-admit.json --json
```

### Missing Input Source & Case-or-Controversy Guard
`canon-clerk dismiss` requires an underlying filing (positional `TARGETS`, `-`, `--diff <PATH|->`, `--all-targets`, pull request metadata flags, or `--caseload <PATH|->` with `.intake` populated). Naked or abstract canon-only invocations fail fast with exit code `2` (Usage Error).

### CLI Flags & Environment
- `TARGETS` / `-` (Positional): Target file paths, directories, globs, or `-` to read newline-delimited target paths from standard input.
- **Shared Filing Source & Metadata Controls:** Accepts the shared filing source and metadata flags defined in [`intake.md` §5](intake.md#5-driving-adapter-cli).
- **Shared Canon Selection Controls:** Accepts the shared canon selection scope flags defined in [`discover.md` §5](discover.md#5-driving-adapter-cli).
- `--dismiss-concurrency <COUNT>` (`CANON_CLERK_DISMISS_CONCURRENCY`; config key: `nodes.dismiss.concurrency`): Positive integer (`>= 1`) bounding concurrent in-flight per-case dismissal calls.
- `--admit-threshold <FLOAT>`, `--admit-concurrency <COUNT>`, `--admit-model <PROVIDER:MODEL>`: Upstream micro admissibility options accepted transitively.
- `--docket-threshold <FLOAT>`, `--docket-batch-size <COUNT>`, `--docket-concurrency <COUNT>`, `--docket-model <PROVIDER:MODEL>`: Upstream macro jurisdiction options accepted transitively.
- **Shared Provider, Model, Credential, Endpoint & Thinking Controls:** Accepts `--dismiss-model` and shared provider/credential/endpoint/thinking overrides per [`../providers.md` §5](../providers.md#5-shared-provider-credential-endpoint--thinking-controls).
- **Shared Transport & Diff Head-Context Controls:** Accepts the shared transport controls per [`../transport.md`](../transport.md) and the shared diff head-context control per [`../exhibits.md` §2](../exhibits.md#2-diff-exhibit-head-context-budget).
- `--format <stylish|json|compact>`, `--sort <canon|score-asc|score-desc>`, `--caseload <PATH|->`, `--output-caseload <PATH>`, `--json`, `-v`/`--verbose`, `--log-file <PATH>`.

### CLI Output Modes
- **`stylish` (Default):** Renders the **Pipeline Funnel Receipt** followed by the Dismissal Manifest summarizing `dismissed`, `retained`, and `escalated` cases and exhibit counts (with per-case detail blocks for non-dismissed cases, and `[dismissed]` blocks when `-v` is active).
- **`compact`:** Emits unadorned tab-separated `<canon>\t<disposition>\t<reason>\t<summary>` records ordered per `--sort`.
- **`json` / `--json`:** Emits the complete cumulative `Caseload` JSON envelope containing the full `.dismissal` container.

### CLI Exit Codes
- **0:** Dismissal screening completed (including clean upstream short-circuits and all-dismissed runs).
- **1:** Candidate canon static validation failure (`validation.has_errors` is `true`) or local workspace I/O runtime error.
- **2:** Usage error, missing filing source or Case-or-Controversy guard violation, invalid or out-of-closure flags, conflicting `stdin` operands, missing closure API credentials, or model provider error.
