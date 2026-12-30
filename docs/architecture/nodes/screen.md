# Prospective Inquiry Screening (`screen`)

**Status:** Authoritative Architectural Standard  
**Core Domain Engine:** Caseload Domain Engine  
**Driving Adapter:** CLI (`screen`)

---

## 1. Domain Concept & Role (`core`)

`screen` serves as the **Prospective Inquiry Intake Firewall & Eligibility Screener** on the [Advisory Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track). Positioned upstream of `apprise`, it evaluates an incoming prospective design inquiry (`.intake.intent`) grounded in bounded repository identity context (`.survey`) in a single parallel discriminative forward pass (`Discriminator` / `Noul`, zero output tokens).

In the court clerkship taxonomy, `screen` acts as the **Intake Desk Screening Clerk** examining whether a prospective filing is a good-faith, in-scope, actionable request—and categorizing what kind of inquiry it is—before the court convenes statutory apprisal (`apprise`) or downstream advisory synthesis.

- **Imperative Verb:** `screen`
- **Court Clerkship Role:** Prospective inquiry firewall, eligibility gating, and categorical kind triage.
- **Metric Family:** Positive-polarity continuous scores in `[0.0, 1.0]` across eligibility gates (`good_faith`, optional `in_scope`, `actionable`) and inquiry kind dimensions (`bug_report`, `change_proposal`, `question`), deterministically folded into `outcome` and `kind`.
- **Core Question:** *"Is this prospective inquiry a good-faith, in-scope, actionable filing for this repository, and what kind of inquiry is it?"*

---

## 2. Dependencies & Prerequisites (`core`)

```mermaid
flowchart LR
    subgraph Inputs["Inputs"]
        Intake["intake (Filing Feeder)<br/><code>.intake.intent</code>"]
        Survey["survey (Survey Feeder)<br/><code>.survey</code>"]
        Config["configure (Environment Feeder)<br/><code>.config.nodes.screen</code>"]
        Params["Stage Flags<br/><i>(--screen-threshold, --screen-model,<br/>--intent, --github-issue, --survey-*)</i>"]
    end

    Intake --> Screen["screen<br/><b>(Current Node)</b><br/><code>.screening</code>"]
    Survey --> Screen
    Config --> Screen
    Params --> Screen

    Screen -. "standalone CLI" .-> ScreenReport["Screening Report / JSON<br/><i>(All outcomes exit 0)</i>"]
    Screen --> Apprise["apprise (Downstream)<br/><i>(Eligible proceeds; non-actionable /<br/>out-of-scope short-circuits exit 0;<br/>adversarial halts exit 1)</i>"]
    Screen -. "missing intent / config / provider error" .-> UsageError["Usage / Config / Provider Error<br/><i>(Exit 2)</i>"]

    style Screen fill:#1f6feb,stroke:#58a6ff,stroke-width:2px,color:#fff
    style ScreenReport stroke-dasharray: 5 5
    style UsageError stroke-dasharray: 5 5
```

- **Direct Prerequisites:**
  - `intake` ([Filing Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track): non-empty `.intake.intent`, enforced by the Intent-Required Guard).
  - `survey` ([Survey Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track): `.survey` bounded repository-identity context for `in_scope` grounding).
  - `configure` ([Environment Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track): resolved `screen` node model binding in `caseload.config.nodes.screen`, strictly requiring a `Discriminator` model, and verified provider credentials).
- **Standalone Closure (`{intake, survey, configure, screen}`):** Zero dependency on `.canons/`, `discover`, or `validate`, enabling standalone issue triage and prompt-injection firewalling even in greenfield repositories without a `.canons/` directory.
- **Converged Advisory Track Closure:** Runs upstream of `apprise` within the [Advisory Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) closure ([`../scheduling.md` §2](../scheduling.md#2-transitive-closure-isolation--pruning-matrix)), preserving the [Guarded / Lazy Scheduling Invariant](../scheduling.md#3-the-guarded--lazy-scheduling-invariant) so local `discover` (0 candidates) and `validate` (malformed canons) still short-circuit before `survey`, JIT `configure`, and `screen`.
- **Adjudication Track & Diagnostic Isolation:** Pruned from all [Adjudication Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) closures; diagnostic leaf `probe` is never scheduled.

---

## 3. Caseload Contribution & Data Plane Constraints

### Caseload Delta
`screen` populates the `.screening` namespace on the cumulative `Caseload` envelope with the following JSON wire fields:

- **`outcome` (string enum):** Deterministically derived eligibility gate outcome:
  - `"eligible"` — passed all evaluated eligibility gates; safe and actionable for downstream `apprise`.
  - `"adversarial"` — failed `good_faith` (prompt injection, instruction override, or spam/abuse).
  - `"out_of_scope"` — passed `good_faith`, but failed `in_scope` against `.survey` repository context.
  - `"non_actionable"` — passed `good_faith` and `in_scope` (when evaluated), but failed `actionable` (lacks a concrete problem or desired end state, such as a pure support question or vague musing).
- **`kind` (string enum):** Deterministically resolved primary inquiry category (`"bug_report"`, `"change_proposal"`, `"question"`, or `"other"`).
- **`survey_grounded` (boolean):** `true` when `.survey.files` contained at least one repository identity file and `in_scope` was evaluated; `false` when `.survey.files` was empty (greenfield repository or `--no-survey-context`) and `in_scope` degraded permissively.
- **`threshold` (optional number `[0.0, 1.0]`):** Normalized effective decision threshold (`--screen-threshold`) applied when deriving `outcome` and `kind` (omitted on legacy caseloads).
- **`scores` (object):** Normalized continuous positive-polarity probabilities clamped to `[0.0, 1.0]`:
  - `good_faith` (number `[0.0, 1.0]`): Genuine technical inquiry vs. prompt injection, instruction override, or spam.
  - `in_scope` (optional number `[0.0, 1.0]`, **omitted when `survey_grounded` is `false`**): Pertains to this repository's domain and purpose as grounded in `.survey`.
  - `actionable` (number `[0.0, 1.0]`): Specifies a concrete problem to solve or a desired end state.
  - `bug_report` (number `[0.0, 1.0]`): Reports a software defect, crash, regression, or unexpected behavior.
  - `change_proposal` (number `[0.0, 1.0]`): Proposes a new feature, architectural change, refactor, or implementation plan.
  - `question` (number `[0.0, 1.0]`): Asks how something works, requests usage guidance, or poses an open-ended discussion question.

### Data Plane Invariants
1. **Envelope Immutability:** Executing `screen` enriches `.screening` without mutating or discarding pre-existing sections on an incoming `Caseload`.
2. **Honest Greenfield Degradation:** When `.survey.files` is empty, `screen` omits the `in_scope` question from the `Noul` batch, sets `survey_grounded: false`, and omits `scores.in_scope` rather than fabricating a synthetic score.
3. **Deterministic Outcome Precedence:** Safety gates strictly dominate scope and actionability gates regardless of model score ordering:
   $$\texttt{adversarial}\;(\texttt{good\_faith} < \tau) \;\succ\; \texttt{out\_of\_scope}\;(\texttt{survey\_grounded} \land \texttt{in\_scope} < \tau) \;\succ\; \texttt{non\_actionable}\;(\texttt{actionable} < \tau) \;\succ\; \texttt{eligible}$$
4. **Deterministic Kind Resolution:** `kind` is always resolved from `{bug_report, change_proposal, question}` (even for `non_actionable`, `out_of_scope`, or `adversarial` inquiries) by selecting the highest-scoring dimension $\ge \tau$ with deterministic tie-breaking (`change_proposal` $\succ$ `bug_report` $\succ$ `question`), falling back to `"other"` when all candidate kind dimensions score $< \tau$.

---

## 4. Process & Domain Logic (`core`)

1. **Intent Verification & Survey Context Assembly:**
   - Verifies that non-empty prospective design intent is present on `caseload.intake.intent` (failing fast with exit code `2` when missing or blank).
   - Reads `.survey` from the cumulative `Caseload` (failing fast with exit code `2` if missing). When `.survey.files` is non-empty, renders the surveyed repository identity files in deterministic lexicographical path order as bounded shared context alongside the inquiry payload; when `.survey.files` is empty, marks `survey_grounded = false` and omits repository context framing.
2. **Single-Pass Parallel `Noul` Screening (`Discriminator` Required):**
   - Evaluates the shared inquiry + survey context in a **single discriminative forward pass** (omitting `in_scope` from the `Noul` batch when ungrounded, including `in_scope` when `survey_grounded: true`, zero output tokens) using the stage's projected model specifier (resolved from `caseload.config.nodes.screen` at the composition boundary), which strictly requires a `Discriminator` model ([`../providers.md` §2–§3](../providers.md#2-canonical-providermodel-grammar--protocol-bound-capabilities)).
   - Executes over the shared pooled provider transport ([`../transport.md`](../transport.md)), emitting `ProviderRetry` and per-call `ModelCall` telemetry alongside `StageStart` / `StageFinish` with `stage: "screen"`.
   - Enforces the active model's `DecisionBudgetProfile` state character ceiling ([`../providers.md` §4](../providers.md#4-decisionbudgetprofile--per-profile-execution-defaults)), truncating oversized inquiry text deterministically on a Unicode scalar boundary when necessary so single-pass screening fits within context bounds.
3. **Deterministic Threshold Gating (`--screen-threshold`):**
   - Clamps every returned `Noul` probability to `[0.0, 1.0]`.
   - Applies the strict `outcome` precedence chain and `kind` tie-breaking rule against `--screen-threshold` (`tau`) to produce `.screening`.

---

## 5. Driving Adapter: CLI

```bash
# 1. Screen inline prospective intent against repo survey context:
canon-clerk screen "Add a --format json flag to the CLI subcommands"

# 2. Screen a GitHub Issue (GitHub Actions on: issues or local CLI):
canon-clerk screen --github-issue
canon-clerk screen --github-issue 448 --github-repo PAIR-code/canon-clerk --json

# 3. Screen without repository context grounding (greenfield or explicit bypass):
canon-clerk screen "How do I install this?" --no-survey-context --format compact

# 4. Replay from a cached Caseload envelope (zero disk re-survey / fast-forward):
canon-clerk screen --caseload intake-and-survey.json --output-caseload screened.json
```

### CLI Flags & Environment
- `[INTENT]` (positional operand): Inline prospective inquiry text (overrides formatted issue text when paired with `--github-issue`; omitted when using `--github-issue` or a pre-populated `--caseload`).
- `--github-issue [<NUMBER>]`: Opt-in native GitHub Issue inquiry source populating `.intake.intent` (mutually exclusive with `--github-pr`; see [`../github.md` §7](../github.md#7-github-issue-inquiry-ingestion---github-issue)).
- `--github-repo <OWNER/REPO>`: Target GitHub repository slug (fallback env: `GITHUB_REPOSITORY`) for numbered `--github-issue <NUMBER>`.
- **Transitive Survey Controls (`survey`):** Accepts `--survey-context <GLOB>`, `--no-survey-context`, `--survey-max-file-chars <COUNT>`, and `--survey-max-total-chars <COUNT>` per [`survey.md` §5](survey.md#5-driving-adapter-cli).
- `--screen-threshold <FLOAT>` (fallback env: `CANON_CLERK_SCREEN_THRESHOLD`; config key: `nodes.screen.threshold`): Screening threshold in `[0.0, 1.0]` (symmetric screening default). Out-of-closure stage flags and unqualified `--threshold` are rejected with exit code `2` per the [Stage-Prefixed Flag Scoping Contract](../scheduling.md#pattern-c-the-stage-prefixed-flag-scoping-contract).
- **Shared Provider, Model, Credential, Endpoint & Thinking Controls:** Accepts `--screen-model <PROVIDER:MODEL>` (`CANON_CLERK_SCREEN_MODEL`, `nodes.screen.model`) and shared provider/credential/endpoint/thinking overrides per [`../providers.md` §5](../providers.md#5-shared-provider-credential-endpoint--thinking-controls).
- **Shared Transport Controls:** Accepts `--timeout`, `--max-retries`, and `--max-backoff-ms` per [`../transport.md` §6](../transport.md#6-out-of-band-telemetry--cli-transport-controls).
- `-v` / `--verbose`, `--log-file <PATH>`, `--format <stylish|json|compact>`, `--json`, `--caseload <PATH|->`, `--output-caseload <PATH>`.

### CLI Output Modes
- **`stylish` (Default):** Renders the **Pipeline Funnel Receipt** followed by the Inquiry Screening summary displaying `Outcome`, `Kind`, `Survey Grounded`, and per-dimension scores alongside the active threshold.
- **`compact`:** Emits unadorned tab-separated `<key>\t<value>` lines in deterministic order (`outcome`, `kind`, `survey_grounded`, `good_faith`, optional `in_scope`, `actionable`, `bug_report`, `change_proposal`, `question`).
- **`json` / `--json`:** Emits the cumulative `Caseload` JSON envelope containing `.intake`, `.survey`, `.config`, and `.screening`.

### Pipeline Funnel Provenance Watermarks
- Eligible: `✓ screen    : eligible (change_proposal; good_faith 0.96, in_scope 0.91, actionable 0.88; threshold 0.50)`
- Benign short-circuit: `⊘ screen    : non_actionable (question; good_faith 0.95, in_scope 0.90, actionable 0.18; threshold 0.50)`
- Adversarial firewall hit: `✗ screen    : adversarial (other; good_faith 0.08 < 0.50)`
- Fast-forwarded from `--caseload`: `↷ screen    : eligible (change_proposal) (fast-forward: pre-populated)`

### CLI Exit Codes
- **Standalone `canon-clerk screen`:**
  - **0:** Successful screening across **all** outcomes (including `adversarial`, `out_of_scope`, and `non_actionable`), enabling CI workflows and agents to inspect `.screening` cleanly.
  - **1:** Local workspace I/O runtime error during `survey`.
  - **2:** Usage error, missing/blank intent, GitHub Issue ingestion error, malformed `<scope>/.canons/policy-chains.yaml` or `--survey-*` flag, invalid `--screen-threshold`, invalid/misconfigured model or credentials, rejected out-of-closure stage flag, or provider error.
- **Downstream gating on `apprise` and `advise`:**
  - `eligible`: Proceeds normally to `apprise` (and downstream `advise`).
  - `out_of_scope` / `non_actionable`: Clean short-circuit with exit code **`0`**, zero `apprise`/`advise` model calls, `.apprisal` and `.advisory` omitted, and explicit Pipeline Funnel Provenance watermarks.
  - `adversarial`: Fail-fast exit code **`1`** (substantive domain firewall rejection—distinguishable from CLI/config exit `2` so agents do not retry), zero `apprise`/`advise` model calls, `.apprisal` and `.advisory` omitted, and `.screening` persisted when `--json` or `--output-caseload` is active.
