# Advisory Opinion (`advise`)

**Status:** Authoritative Architectural Standard  
**Core Domain Engine:** Caseload Domain Engine  
**Driving Adapter:** CLI (`advise`)

---

## 1. Domain Concept & Role (`core`)

`advise` is the **Generative Advisory Capstone** on the [Apprisal Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--apprisal-track). Positioned directly downstream of `apprise`, it transforms the surviving `"applicable"` canons from discriminative statutory notice—together with `.intake.intent`, `.screening.kind`, bounded repository identity from `.survey`, and the deduplicated union of canon `references:`—into a concise, self-contained, risk-prioritized pre-flight brief populated onto `.advisory`.

In the court clerkship taxonomy, `advise` represents the court issuing a prospective **Advisory Opinion** (*Consilium Praevium*): while `apprise` acts as the fast discriminative notice sieve determining *which* statutes claim jurisdiction, `advise` synthesizes *what those statutes mean in practice* for the specific planned work so frontier AI coding agents and human contributors can cold-read a single structured brief without opening dozens of canon files.

- **Imperative Verb:** `advise`
- **Court Clerkship Role:** Prospective generative advisory opinion and cold-read pre-flight synthesis.
- **Engine Capability:** [`Generator`](../providers.md#2-canonical-providermodel-grammar--protocol-bound-capabilities) (single-turn constrained structured synthesis; non-blocking).
- **Core Question:** *"Given this prospective inquiry, repository identity, applicable governing canons (including `Exception` and `Remediation` clauses), and grounded `references:`, what direct risks, latent omissions, and domain-grouped invariants must the implementer address before writing code?"*

---

## 2. Dependencies & Prerequisites (`core`)

```mermaid
flowchart LR
    subgraph Inputs["Inputs"]
        Apprise["apprise (Apprisal Track)<br/><code>.apprisal</code>"]
        Screen["screen (Apprisal Track)<br/><code>.screening</code>"]
        Survey["survey (Branch C)<br/><code>.survey</code>"]
        Config["configure (Branch B)<br/><code>.config.nodes.advise</code>"]
        Params["Stage Flags<br/><i>(--advise-model, --thinking-level, --reasoning-budget,<br/>--apprise-*, --screen-*, --survey-*,<br/>--intent, --github-issue, --provider)</i>"]
    end

    Apprise --> Advise["advise<br/><b>(Current Node)</b><br/><code>.advisory</code>"]
    Screen --> Advise
    Survey --> Advise
    Config --> Advise
    Params --> Advise

    Advise --> Brief["Advisory Opinion Brief<br/><i>(Stylish / Markdown / JSON, Exit 0)</i>"]
    Advise -. "0 candidates / 0 applicable /<br/>out_of_scope / non_actionable" .-> FastExit["Clean Short-Circuit (Exit 0)<br/><i>Zero generator calls</i>"]
    Advise -. "adversarial inquiry" .-> AdversarialHalt["Firewall Halt (Exit 1)<br/><i>Halted by screen; .advisory omitted</i>"]
    Advise -. "missing intent / unprovisioned model /<br/>provider or flag error" .-> UsageError["Usage / Config / Provider Error<br/><i>(Exit 2)</i>"]

    style Advise fill:#1f6feb,stroke:#58a6ff,stroke-width:2px,color:#fff
    style FastExit stroke-dasharray: 5 5
    style AdversarialHalt stroke-dasharray: 5 5
    style UsageError stroke-dasharray: 5 5
```

- **Direct Prerequisites:**
  - `apprise` (Apprisal Track: `.apprisal` statutory applicability assessments).
  - `screen` (Apprisal Track: `.screening` inquiry firewall outcome and categorical `kind`).
  - `survey` (Branch C: `.survey` bounded repository-identity context).
  - `configure` (Branch B: resolved `Generator` binding in `caseload.config.nodes.advise`, optional reasoning controls, and verified provider credentials across executed closure nodes, evaluated JIT only when heuristic evaluation is required).
- **Transitive Prerequisites:** `intake`, `discover`, `validate`.
- **Upstream `screen` Gating Inheritance:**
  - `.screening.outcome == "adversarial"` halts with exit code `1` before any `apprise` or `advise` model call (`.apprisal` and `.advisory` omitted; `.screening` persisted when `--json` or `--output-caseload` is active).
  - `.screening.outcome` in `{"out_of_scope", "non_actionable"}` short-circuits cleanly with exit code `0` before any `apprise` or `advise` model call (`.apprisal` and `.advisory` omitted).
- **Intent-Required Guard & Default `--all-canons` Scope:** Inherits `apprise`'s Intent-Required Guard (missing or blank intent fails fast with exit code `2`) and default `--all-canons` discovery scope when no explicit target scope or pre-populated `.discovery` is provided.
- **Generative `advise` Model Requirement:** Strictly requires a `Generator` model ([`../providers.md` §2–§3](../providers.md#2-canonical-providermodel-grammar--protocol-bound-capabilities)). Configuring a `Discriminator` model on `advise` or invoking `advise` on a discriminator-only profile (`typesafe`, `local`, or custom `systemone`) without pinning `--advise-model` / `CANON_CLERK_ADVISE_MODEL` / `nodes.advise.model` fails fast in `configure` with exit code `2` (unless short-circuited upstream by zero candidates, non-eligible screening, or zero applicable canons on a pre-populated `--caseload`).
- **Pruned from Execution:** Diagnostic leaf `probe` and the entire [Adjudication Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--apprisal-track) (`classify`, `docket`, `admit`, `vet`, `audit`).

---

## 3. Caseload Contribution & Data Plane Constraints

### Caseload Delta
`advise` populates the `.advisory` namespace on the cumulative `Caseload` envelope with a structured, cold-read-ready advisory brief:

- **`summary` (string):** Concise executive synthesis framing the pre-flight brief for the inquiry's `.screening.kind`.
- **`inquiry_kind` (optional string enum):** Categorical inquiry kind carried from `.screening.kind` (`"bug_report"`, `"change_proposal"`, `"question"`, or `"other"`), omitted when `.screening` was absent.
- **`risks` (array of `AdvisoryRisk`):** Direct risks or conflicts where carrying out the proposal *as written* contradicts or endangers governing canons. Each item contains:
  - `title` (string): Short risk headline.
  - `detail` (string): Concrete explanation of the conflict and how to mitigate it.
  - `canon_paths` (sorted, deduplicated array of strings): Verified `"applicable"` `canon_path` identifiers from `.apprisal`.
- **`omissions` (array of `AdvisoryOmission`):** Latent omissions, required safeguards, companion documentation (`docs/architecture/`, `README.md`, `SPEC.md`, `llms.txt`), or CLI/test invariants overlooked by the proposal as written. Each item contains:
  - `title` (string): Short headline naming the overlooked artifact or safeguard.
  - `detail` (string): Concrete explanation of what must be added or updated.
  - `artifact_paths` (sorted, deduplicated array of strings, omitted when empty): Exact workspace-relative POSIX paths grounded in `.survey` and `references:`.
  - `canon_paths` (sorted, deduplicated array of strings): Verified `"applicable"` `canon_path` identifiers from `.apprisal`.
- **`guidance` (array of `AdvisoryGuidanceGroup`):** Self-contained, theme-clustered domain guidance distilling applicable canon invariants, `Exception` clauses, and `Remediation` directives so a cold-reading agent does not need to open dozens of canon files. Each group contains:
  - `theme` (string): Concise domain cluster label.
  - `items` (array of `AdvisoryGuidanceItem`): Each containing `guidance` (string) and `canon_paths` (sorted, deduplicated array of verified `"applicable"` `canon_path`s).
- **`suppressed_baseline_canons` (sorted, deduplicated array of strings, omitted when empty):** Verified `"applicable"` universal PR-hygiene baseline canons intentionally collapsed/omitted from the primary brief because the inquiry does not put them at risk.
- **`provenance` (`AdvisoryProvenance`):** Deterministically computed grounding and coverage metadata:
  - `applicable_canons` (sorted array of strings): Complete set of `"applicable"` `canon_path`s from `.apprisal` supplied to `advise`.
  - `cited_canons` (sorted array of strings): Union of all `canon_path`s explicitly cited across `risks`, `omissions`, and `guidance`.
  - `survey_files` (sorted array of strings, omitted when empty): Workspace-relative POSIX paths from `.survey.files` injected into the prompt.
  - `grounded_references` (sorted array of strings, omitted when empty): Deduplicated workspace-relative POSIX `references:` paths resolved and injected from the trusted checkout.
  - `omitted_references` (sorted array of strings, omitted when empty): Matched `references:` paths excluded due to aggregate reference context ceilings or unreadable/binary content.

### Data Plane & Domain Invariants
1. **Envelope Immutability:** Executing `advise` enriches `.advisory` without mutating or discarding pre-existing sections on an incoming `Caseload`.
2. **Strict `canon_path` Grounding:** Every `canon_path` cited in `risks`, `omissions`, `guidance`, and `suppressed_baseline_canons` MUST belong to `.apprisal`'s `"applicable"` `canon_path` set. Unknown, dismissed, or hallucinated `canon_path`s are rejected as malformed structured output (exit code `2`) rather than silently dropped.
3. **Empty-Applicable Short-Circuit:** If `.apprisal` contains zero `"applicable"` canons, `advise` attaches an empty `.advisory` record (`risks: []`, `omissions: []`, `guidance: []`, empty `applicable_canons`) and exits `0` immediately with zero generator calls.
4. **Canonical Determinism:** All `canon_paths`, `artifact_paths`, `suppressed_baseline_canons`, and `provenance` lists sort and deduplicate lexicographically, and prompt inputs (applicable canons, `.survey.files`, and deduplicated `references:`) assemble in deterministic order.
5. **Replay Boundary (`--caseload`):** Replaying `canon-clerk advise --caseload <apprise-caseload.json>` achieves zero-LLM-spend for upstream `screen`/`apprise` and zero-disk-read for `.survey` repository identity, while reading applicable canon statutes and `references:` from the trusted workspace checkout (matching `audit` replaying from `vet`).

---

## 4. Process & Domain Logic (`core`)

1. **Prerequisite Verification & Short-Circuit Checks:**
   - Verifies that `.intake.intent` (non-empty) and `.apprisal` are present and that static canon validation succeeded (`.validation.has_errors` is `false`).
   - Collects all `"applicable"` canons from `.apprisal.assessments` in deterministic lexicographical `canon_path` order.
   - If zero canons are `"applicable"`, attaches an empty `.advisory` record (carrying `.screening.kind` and `.survey.files` keys when present) and returns immediately with zero generator calls.
2. **Grounded Input Assembly:**
   - **Inquiry & Screening Context:** Injects `.intake.intent`, prospective discovery/target scope, and `.screening.kind` (adapting advisory framing: e.g., defect root-cause & regression invariants for `bug_report`, architectural & companion-artifact contracts for `change_proposal`, conceptual boundaries for `question`).
   - **Repository Identity (`.survey`):** Injects bounded repository-identity files directly from `.survey.files` in deterministic lexicographical path order without re-probing disk.
   - **Applicable Governing Statutes:** Injects each `"applicable"` canon's `canon_path`, `apprisal_score`, title, primary normative invariant, `Exception` clauses, `Remediation` directive, and optional `Rationale`/`Precedent` context in deterministic order.
   - **Deduplicated `<scope>/`-Bounded `references:`:** Computes the deduplicated union of frontmatter `references:` paths across all applicable canons (skipping files already injected verbatim via `.survey.files` to prevent duplicate context), resolved strictly within `<scope>/` from the trusted workspace checkout under bounded per-file and aggregate character ceilings. When the aggregate ceiling is reached, prioritizes references cited by the most applicable canons (tie-broken lexicographically) and records any excluded paths in `provenance.omitted_references`.
3. **Single-Turn Constrained Structured Synthesis (`Generator` Required):**
   - Dispatches a single isolated generation turn over the shared pooled provider transport ([`../transport.md`](../transport.md)) at `temperature: 0.0` using the stage's projected model specifier (resolved from `caseload.config.nodes.advise` at the composition boundary), forwarding explicit `thinking_level`/`reasoning_budget` overrides or defaulting to qualitative thinking level `"low"` (`includeThoughts: true`), matching `audit`.
   - Emits `StageStart`, `ProviderRetry` (when applicable), `ModelCall`, `Thought`, and `StageFinish` telemetry with `stage: "advise"`.
   - Enforces a constrained JSON Schema whose `canon_path` item schemas dynamically constrain values to the exact `"enum"` of applicable `canon_path`s from `.apprisal`, paired with strict post-decode validation rejecting any unknown or non-applicable `canon_path`.
   - Instructs the generator to surface concrete risks and latent omissions first, group remaining guidance by domain theme, and collapse universal PR-hygiene baselines into `suppressed_baseline_canons` unless the inquiry actively endangers them.

---

## 5. Driving Adapter: CLI

```bash
# 1. Full-corpus pre-flight advisory brief from design intent (defaults to --all-canons):
canon-clerk advise --intent "Add a --format markdown flag to canon-clerk advise"

# 2. Pure cold-read Markdown for AI coding agents or GitHub Issue comment publishing:
canon-clerk advise --github-issue 398 --format markdown

# 3. Narrow prospective advisory to specific target paths:
canon-clerk advise --intent "Refactor provider cooldown gating" src/provider

# 4. Zero-spend upstream replay from a saved apprise Caseload:
canon-clerk advise --caseload apprise-caseload.json --format markdown

# 5. Archive cumulative Caseload JSON alongside terminal output:
canon-clerk advise --github-issue --format markdown --output-caseload advise-caseload.json

# 6. Hybrid provider setup (TypeSafe discriminator sieve + Gemini generator capstone):
canon-clerk advise --intent "Add custom policy chain" --provider typesafe --advise-model google:gemini-4-carbon
```

### CLI Flags & Environment
- **Filing & Scope Controls:** Accepts all `apprise` filing/scope flags (`TARGETS` / `-`, `--intent <TEXT>`, `--github-issue [<NUMBER>]`, `--github-repo <OWNER/REPO>`, shared [`intake.md` §5](intake.md#5-driving-adapter-cli) filing source flags, and shared [`discover.md` §5](discover.md#5-driving-adapter-cli) canon selection controls with default `--all-canons`).
- **Transitive Apprisal Track Controls:** Accepts `--survey-*` / `--no-survey-context` ([`survey.md` §5](survey.md#5-driving-adapter-cli)), `--screen-model`, `--screen-threshold` ([`screen.md` §5](screen.md#5-driving-adapter-cli)), and `--apprise-model`, `--apprise-threshold`, `--apprise-batch-size`, `--apprise-concurrency` ([`apprise.md` §5](apprise.md#5-driving-adapter-cli)).
- **`advise` Stage Controls:**
  - `--advise-model <PROVIDER:MODEL>` (`CANON_CLERK_ADVISE_MODEL`; config key: `nodes.advise.model`): Canonical `Generator` model override.
  - Intentionally defines **no** `--advise-threshold`, `--advise-batch-size`, or `--advise-concurrency` knobs (single-turn non-blocking synthesis).
- **Stage-Prefixed Flag Scoping:** Rejects unqualified generic flags and out-of-closure [Adjudication Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--apprisal-track) flags (`--classify-*`, `--docket-*`, `--admit-*`, `--vet-*`, `--audit-*`) with exit code `2` per [`../scheduling.md` §4](../scheduling.md#pattern-c-the-stage-prefixed-flag-scoping-contract).
- **Shared Provider, Credential, Endpoint, Thinking & Transport Controls:** Accepts shared provider/credential/endpoint/thinking overrides per [`../providers.md` §5](../providers.md#5-shared-provider-credential-endpoint--thinking-controls) and `--timeout`, `--max-retries`, `--max-backoff-ms` per [`../transport.md` §6](../transport.md#6-out-of-band-telemetry--cli-transport-controls).
- **Output & Caseload I/O:** `--format <stylish|markdown|json>` (default: `stylish`; no `compact` TSV format), `--json`, `--caseload <PATH|->`, `--output-caseload <PATH>`, `-v`/`--verbose`, `--log-file <PATH>`.

### CLI Output Modes
- **`stylish` (Default):** Renders the **Pipeline Funnel Provenance Receipt** followed by the structured human-readable Advisory Opinion brief (Summary, Direct Risks, Latent Omissions, Grouped Domain Guidance, and compact Provenance).
- **`markdown`:** Emits pure, cold-read-ready GitHub Flavored Markdown on `stdout` with zero ANSI escape codes, semantic headings, exact `canon_path` and workspace file-path citations, and compact provenance—optimized for direct AI agent consumption and automated GitHub Issue comment publishing.
- **`json` / `--json`:** Emits the cumulative `Caseload` JSON envelope containing `.advisory` (or omitting `.advisory` when short-circuited by `screen`).

### Pipeline Funnel Provenance Watermarks
- Executed with applicable canons: `✓ advise    : <R> risk(s), <O> omission(s), <G> guidance group(s) (<C>/<A> canons cited)`
- Empty-applicable short-circuit: `⊘ advise    : 0 applicable canons (fast-forward: empty advisory)`
- Fast-forwarded from `--caseload`: `↷ advise    : <R> risk(s), <O> omission(s), <G> guidance group(s) (fast-forward: pre-populated)`
- Skipped due to upstream `screen` non-eligible or adversarial halt: `⊘ advise    : (fast-forward: screen <outcome>)`

### CLI Exit Codes
- **0:** Successful advisory synthesis (non-blocking prospective advisory), empty-applicable short-circuit (empty `.advisory`), zero-candidate short-circuit, or upstream `screen` `out_of_scope` / `non_actionable` short-circuit (`.advisory` omitted).
- **1:** Candidate canon static validation failure (`validation.has_errors` is `true`, evaluated before checking credentials), upstream `screen` `adversarial` firewall halt (`.advisory` omitted), or local workspace I/O runtime error.
- **2:** Usage error, missing/blank intent, invalid or out-of-closure flags, unprovisioned or `Discriminator` `--advise-model`, missing API credentials, GitHub Issue ingestion error, or model provider error (including malformed structured output or unknown `canon_path`).
