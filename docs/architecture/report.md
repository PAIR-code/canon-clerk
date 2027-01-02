# Caseload Reporting & Pipeline Visualization (`report`)

**Status:** Authoritative Architectural Standard  
**Domain Concept:** Read-Only Caseload Projection, Telemetry Join & Self-Contained Visual Reporting  
**Driving Adapter:** CLI (`report`)

---

## 1. Domain Concept & Architectural Role

Canon Clerk's evaluation pipeline performs multi-stage filtering and adjudication across the [Caseload DAG](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track). Because the cumulative `Caseload` envelope preserves every executed stage's substantive decisions—including candidate discovery, semantic pruning, case dismissal, exhibit admissibility, prima facie vetting, discriminative trial dispositions and localized anchors, and judicial annotations—an entire run can be projected offline into diagnostic and persuasive visual reports.

Unlike Canon Clerk's [Caseload DAG stage verbs](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track), **`report` is a read-only projection command outside the Caseload DAG**:

- **No Upstream Execution:** `report` never triggers DAG stages, never reads workspace canons, never requires provider credentials, and expends 0 tokens.
- **No Caseload Mutation:** `report` adds no namespace to `Caseload` and never modifies the input envelope.
- **Partial & Complete Compatibility:** Gracefully projects any valid `Caseload` envelope—whether stopped early (e.g., at `discover`, `docket`, `admit`, or `vet`) or completed through `audit`.

```mermaid
flowchart LR
    Caseload["Caseload JSON<br/>(&lt;CASELOAD|-&gt;)"] --> Model["ReportModel<br/>(Pure Deterministic Projection)"]
    Log["Telemetry JSONL<br/>(optional --telemetry &lt;PATH&gt;)"] -.-> Model
    Model --> Html["Self-Contained HTML<br/>(--format html · Inline SVG + CSS/JS)"]
    Model --> Md["GFM + Mermaid<br/>(--format markdown)"]
    Model --> Json["Structured JSON<br/>(--json)"]
```

---

## 2. Pure View-Model Projection (`ReportModel`)

Reporting strictly abides by Hexagonal Architecture: domain projection is decoupled from output formatting and filesystem/CLI I/O.

1. **Deterministic Input Projection:**  
   `ReportModel` projects a borrowed `Caseload` (RFC 8259 JSON) plus an optional slice of out-of-band `TelemetryEvent` records (JSON Lines / NDJSON) into a normalized, canonically ordered view-model capturing:
   - **Filing Summary:** PR title (when present), modified file manifest and line stats, and terminal verdict status.
   - **Caseload Sieve Funnel & Stage Execution State:** Stage-by-stage canon and exhibit attrition counts (`corpus` → `candidates`/`un-triggered` when `Caseload.discovery.corpus_count`—the policy-active statutory corpus excluding unenabled `extended:` packs and unconditionally denied canons—is present, followed conditionally by `classify` `forwarded`/`pruned` when pipeline `classify` executed, then `docketed`/`dismissed` → `admitted`/`excluded` → `vetted`/`contested` → `pass`/`fail`), plus explicit per-stage execution flags (`discover`, `classify`, `docket`, `admit`, `vet`, `audit`) derived directly from `Caseload`'s stage namespaces (so unexecuted stages are cleanly distinguished from executed zero-input stages, including legacy/no-vet caseloads), sieve pruning percentage, and a granular `vet` outcome breakdown derived retroactively from typed vetting scores and effective stage thresholds: contested cohorts (`insufficient evidence` and `unverified exception`, with `insufficient evidence` taking precedence when both direct-compliance and exception-claim triggers fire—so `unverified exception` applies only when direct compliance meets the prima facie bar, an exception claim is raised, and no declared exception is verified—each tracked separately into `audit` `pass`/`fail`) and cleared cohorts (`prima facie compliant`, `exception satisfied`, and `de facto compliant`, folding multi-slice mixed clearance paths into `prima facie compliant`). Falls back cleanly to starting at `candidates` when projecting legacy caseloads that omit `corpus_count`, and omits the `classify` stage cleanly when `classify` was skipped, absent, or run standalone.
   - **Score Distributions & Gate Margins:** Per-stage numeric score collections paired with their effective stage thresholds persisted on `Caseload` (falling back to the governing defaults in [`overview.md` §4](overview.md#4-the-clerkship-sequence-colorability--admissibility--vetting--compliance) when projecting legacy caseloads that omit threshold fields) so borderline or flaky scores are immediately visible.
   - **Per-Canon Lifecycle Records:** Unified view of each candidate canon across `classify`, `docket`, per-exhibit `admit`, `vet`, and `audit` (including `compliance_summary`, optional `remediation`, and `annotations[]`), sorted deterministically by terminal severity (`fail` → `audit_pass` → `vetted` → `admit_excluded` → `docket_dismissed` → `classify_pruned`) and score. When `.classification` is populated on the `Caseload`, `report` preserves it on the structured JSON projection for downstream inspection without emitting a verbose raw score table in HTML or Markdown.
   - **Optional Operational Telemetry Join:** When `--telemetry <PATH>` is supplied, joins out-of-band telemetry lifecycle events (defined in [`overview.md` §8](overview.md#8-observability--the-telemetry-event-stream)) onto the view-model without polluting `Caseload`'s deterministic schema. When omitted, `report` renders the `Caseload` projection alone without timing or token overlays.
2. **Honest Schema Fidelity:**  
   Structural UI blocks map strictly 1-to-1 to typed fields in `Caseload` (such as `compliance_summary`, optional `remediation`, and `annotations[]`) rather than inferring fake structure via heuristics on free-form model prose.

---

## 3. Output Renderers & Governing Standards

### Self-Contained HTML (`--format html`, default)
Conforms to the **WHATWG HTML Living Standard**, **W3C SVG 2**, and **W3C CSS Media Queries Level 5** (`prefers-color-scheme`), producing a single zero-external-asset HTML document that opens cleanly offline (including from downloaded CI artifact archives) with no CDN or third-party script dependencies:

1. **Header & Failing Canon Jump-Link Callout:**
   - Renders a lean header (schema/verdict/telemetry badges, PR title, and verdict summary) without redundant KPI strips or header stat boxes so **The Caseload Sieve** sits immediately at the top of the viewport.
   - Whenever `audit_failed > 0`, renders a compact, scannable callout directly below the header (above **The Caseload Sieve**) listing each failing canon as an anchor link (`#trial-<anchor_id>`) jumping straight to its Forensic Trial `<details>` record (functional with JavaScript disabled, and enhanced with smooth scrolling and auto-opening when JavaScript is enabled). Omitted entirely on `PASS` or partial caseloads with zero failures.
2. **Pure Inline SVG Visualizations (W3C SVG 2):**
   - **The Caseload Sieve:** Responsive horizontal Sankey attrition funnel scaling cleanly to narrow viewports without horizontal overflow. When `Caseload.discovery.corpus_count` is present, prepends a leading `corpus` stage showing deterministic zero-token pruning (`candidates` vs. `un-triggered`) using sublinear bar scaling so downstream heuristic flows remain legible under skewed corpus-to-candidate ratios; gracefully falls back to the corpus-less layout on legacy caseloads. When pipeline `classify` executed, inserts a `classify` column between `discover` and `docket` separating `forwarded` candidates from `pruned` candidates eliminated by `semantic-class:` rules while preserving exact count conservation across columns; omits the column cleanly when `classify` was skipped, absent, or run standalone. The `vet` column breaks outcomes into semantically colored bars—omitting zero-count bars dynamically—grouping contested escalations above cleared terminations: `insufficient evidence` (blue, taking precedence on dual-trigger contests) and `unverified exception` (amber) each emit distinct ribbons into `audit` `FAIL` and `PASS`, while `prima facie compliant`, `exception satisfied`, and `de facto compliant` (green) terminate at `vet`. Pipeline stage headers remain at normal weight without ghost bars; the header sub-label slot (which displays stage latency when `--telemetry` is provided) labels empty stage columns as `not run` (with an SVG `<title>` tooltip) when the stage's `Caseload` namespace is absent, or `skipped` (taking precedence over zero-work latency) when the stage was scheduled but received zero cases because upstream stages pruned or cleared all candidates. Whenever `not run` and/or `skipped` appears in the diagram, a compact conditional legend rider renders directly below `<svg>` inside the card defining only the label(s) present (omitted entirely on normal full runs where neither appears).
   - **Per-Stage Score Polarization & Gate Margins:** Dedicated full-width cards following the pipeline's expand-then-compress cardinality progression (conditional `Classify Scores` [assessed `semantic-class` slug × exhibit] → `Docket Scores` [cases] → `Admit Scores` [canon × exhibit, plus per-chunk granularity when exhibits were partitioned] → `Vet Exhibit Scores` [canon × admitted file exhibit] → `Vet Case Scores` [cases] → `Audit Scores` [contested cases], dynamically numbered for executed stages), each pairing an explanatory threshold-aware subtitle and stage-specific legend with a standalone inline SVG strip plot (`0.00`–`1.00` grid, decision threshold line, borderline margin band, and polarity labels). When `Caseload.classification.scores` contains at least one scored `(exhibit, semantic_class)` entry (in either pipeline or standalone `classify` runs), `Classify Scores` renders ahead of `Docket Scores` with one horizontal strip row per assessed `semantic-class` slug in deterministic alphabetical order against `classification.threshold` (`Matched` vs. `Not matched`, with full exhibit-path tooltips and dynamically widened left-margin padding for longer slugs); it is omitted cleanly when `classify` was skipped, absent, or produced no scores. Within `Admit Scores`, when at least one exhibit has persisted `chunks`, a `chunk` row renders above the max-pooled `exhibit` row sharing the same `0.00`–`1.00` axis and `admit` threshold line (with per-chunk line ranges and `(peak)` indicated in tooltips); when zero exhibits were chunked (or on legacy caseloads), the existing single-row `admissible` layout is preserved unchanged. Within both `Vet Exhibit Scores` and `Vet Case Scores`, conditional gate rows appear in evaluation order—`present` (governed-construct presence vs. `construct_present_threshold`), `diff` (diff-triggered violation detector vs. `diff_triggered_threshold`, emitted strictly on diff filings), `evidence` (initial evidence sufficiency vs. `evidence_sufficient_threshold`, case-level only), `exception` (exception-claim escalation vs. `exception_threshold`), `exc sat` (statute-aware exception satisfaction vs. `exception_satisfied_threshold`, emitted strictly for exception-bearing canons), and `compliant` (direct compliance & final outcome)—with clearance and context-enriched re-vet (`revet_outcome`) provenance tooltips (per [`nodes/vet.md` §3](nodes/vet.md#caseload-delta)); rows without scores are omitted cleanly on legacy caseloads. `Vet Exhibit Scores` is automatically omitted on legacy caseloads (when `exhibit_scores` is empty) or single-file filings where it adds no granularity over the case-level card, in which case the case-level card renders as `Vet Scores`.
   - **Execution Waterfall & Token Profile:** Wall-clock stage timeline and prompt/output token breakdown (rendered whenever `--telemetry` is provided).
   - **Token Volume & Effective Burst Rate (TPM):** Paired horizontal bar charts contrasting per-stage prompt vs. output/reasoning token volume and effective burst throughput (`tokens / duration`) alongside API call counts (rendered whenever `--telemetry` is provided).
3. **Responsive Canon × Exhibit Lifecycle Matrix:**
   - Defaults to a compact layout (`Canon`, `docket`, inline `admit` exhibit score pills—enriched with per-exhibit `vet` clearance/contestation status styling and hover tooltips when `exhibit_scores` is populated, plus chunk provenance badges and per-chunk score breakdowns in tooltips when `chunks` is populated on multi-chunk exhibits—`vet` with optional gate scores/tooltips, and `Outcome` with clearance provenance when cleared via construct absence or verified exception) that scales to narrow screens and large pull requests without horizontal scrolling, paired with a `Compact` / `Full Grid` toggle for wide monitors.
   - Filterable by lifecycle cohort (`Docketed`, `Active`, `Contested`, `Failed`, `Dismissed`, plus a conditional `Pruned` cohort when `classify` pruned one or more candidates).
4. **Forensic Trial Records:**
   - Native HTML `<details>`/`<summary>` accordions (WHATWG HTML Living Standard; functional with JavaScript disabled).
   - Safe CommonMark / GitHub Flavored Markdown rendering of `compliance_summary` prose and, when present on failing trials, a distinct structured `Remediation` callout block.
   - Structured `CodeAnnotation` blocks anchored onto unified diff context hunks extracted from `intake.diffs[path].patch` (with graceful header-and-message fallback when a patch is absent or out of range).
5. **Security & Theming:**
   - All untrusted text (PR titles, file paths, canon identifiers, diffs, and model prose) is strictly HTML-escaped.
   - Supports automatic dark and light themes via CSS Media Queries Level 5 (`prefers-color-scheme`) custom properties, with embedded CSS and minimal progressive-enhancement vanilla JavaScript.

### GitHub Flavored Markdown + Mermaid (`--format markdown`)
Conforms to the **GitHub Flavored Markdown (GFM) Specification** and **Mermaid** diagram syntax (`flowchart LR` and `xychart-beta`), producing portable Markdown suitable for GitHub Check Runs (`--publish-github-check`), `$GITHUB_STEP_SUMMARY`, pull request comments, and documentation:

- **Action-First Layout:** Renders the headline verdict banner (with optional 1-click `--report-url` link, filing title, verdict summary, and wall-clock/token telemetry summary), followed immediately by **Forensic Trial Records** (failing `<details open>` records first, then passing `<details>` records) and the collapsible **Active Docket Summary** table, with Mermaid visualizations placed at the end of the report so contributors act on failures immediately above the fold. Under character-budget constraints (`max_chars`, such as the GitHub Checks API character limit), structure-aware progressive truncation allocates budget in that same priority order so failing trial records are protected while Mermaid charts drop first.
- **Partitioned Check Run Output:** For standalone GitHub Check Runs, `output.summary` contains the headline banner plus (whenever `audit_failed > 0`) a compact `> [!CAUTION]` failing-canons callout with linked canon names and annotation counts, while `output.text` renders the Forensic Trial Records, Active Docket Summary, and Mermaid visualizations in the same top-to-bottom order.
- **Canon & Source Deep Links:**
  - Built-in `standard:` and `extended:` canons outlink deterministically to their source definition on `PAIR-code/canon-clerk` (`main`).
  - Workspace-local canons outlink to `<server>/<owner>/<repo>/blob/<base_ref>/<canon_path>` when repository link context is supplied (populated automatically in CI from `GITHUB_SERVER_URL`, `GITHUB_REPOSITORY`, and `GITHUB_BASE_REF` defaulting to `main`), guarding against absolute or `..` traversal paths and falling back to plain code spans offline.
  - Inside Forensic Trial `<details>` records, `<summary>` retains a plain `<code>` canon identifier (preventing accidental accordion toggling) while a `**Canon:**` metadata line at the top of the body provides the clickable canon link; `> [!CAUTION]` callouts and Active Docket rows link canon identifiers directly.
  - When repository context and a non-empty PR `head_sha` are supplied, `CodeAnnotation` file/line headers render as clickable deep links (`<server>/<owner>/<repo>/blob/<head_sha>/<path>#L<start>` or `#L<start>-L<end>`), falling back to plain `path:L<start>[-L<end>]` offline or when `head_sha` is absent.
- **Forensic Trial Records & Docket:** Collapsible `<details>` Forensic Trial records with distinct `**Remediation:**` guidance (when present) and syntax-highlighted `diff` snippets for `CodeAnnotation` findings, followed by a collapsible Active Docket Summary table.
- **Pipeline Visualizations (Bottom):** Mermaid `flowchart LR` Caseload Sieve diagram (including the leading `corpus` → `candidates` / `un-triggered` stage when `corpus_count` is present and the conditional `classify` → `forwarded` / `pruned` stage when pipeline `classify` ran, falling back cleanly when absent) and horizontal Mermaid `xychart-beta` telemetry charts when telemetry data are present: Stage Latency (wall-clock `ms`), Total Tokens by Stage, and Effective Burst Rate (`TPM`, guarding `duration_ms == 0` and zero-token stages).

### Structured JSON Projection (`--json`)
Conforms to **RFC 8259 (JSON)**, emitting unadorned serialized `ReportModel` JSON to `stdout` (or `-o/--output`) for machine consumption and downstream tooling.

---

## 4. Driving Adapter: CLI (`report`)

Follows Canon Clerk's cross-cutting CLI driving-adapter conventions ([`overview.md` §3](overview.md#3-hexagonal-architecture-the-cli-driving-adapter-vs-core-domain-processing)) and **POSIX.1-2017 Utility Conventions** / **GNU CLI Standards** for positional operands, `-` stdin streaming, `-o/--output`, `--json` stdout purity, and exit code `2` usage diagnostics.

```bash
# Render self-contained HTML from an archived Caseload and telemetry log
canon-clerk report caseload.json --telemetry telemetry.jsonl -o report.html

# Pipe directly from an evaluation stage into Markdown on stdout
canon-clerk audit --diff - --json | canon-clerk report - --format markdown

# Emit structured ReportModel JSON
canon-clerk report caseload.json --json
```

### CLI Operands, Options & `report`-Specific Exit Override

| Operand / Flag | Description | Default |
| :--- | :--- | :--- |
| `<CASELOAD\|->` | Primary positional operand: `Caseload` JSON (RFC 8259) file path, or `-` for `stdin`. | *(required)* |
| `--telemetry <PATH>` | Optional JSON Lines (NDJSON) telemetry log file (see [`overview.md` §8](overview.md#8-observability--the-telemetry-event-stream)). When omitted, renders `Caseload` data without timing/token overlays. | *(none)* |
| `--format <html\|markdown>` | Output report format (`html` or `markdown`). | `html` |
| `--json` | Emit unadorned `ReportModel` JSON (RFC 8259) instead of HTML/Markdown. | `false` |
| `-o, --output <PATH>` | Write rendered report to file instead of `stdout`. | `stdout` |

- **Component-Specific Exit Code `0` Override:** Unlike adjudication gates in [`overview.md` §5](overview.md#5-the-caseload-pipeline-nodes), `report` exits `0` whenever rendering succeeds—even when the underlying `Caseload` verdict is `"fail"`—because `report` is a read-only viewer, not a review gate. Standard usage/input errors still follow [`overview.md` §3](overview.md#3-hexagonal-architecture-the-cli-driving-adapter-vs-core-domain-processing) (exit code `2`).
