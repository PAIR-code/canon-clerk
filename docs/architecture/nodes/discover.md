# Candidate Identification (`discover`)

**Status:** Authoritative Architectural Standard  
**Core Domain Engine:** Caseload Domain Engine  
**Driving Adapter:** CLI (`discover`)

---

## 1. Domain Concept & Role (`core`)

`discover` acts as the **Multi-Plane Relevance Sieve & Dual Pruning Gate** of the pipeline. In the court clerkship taxonomy, it represents the clerk reviewing tendered filings to resolve referenced files, verify state preconditions, enforce monorepo jurisdictional boundaries, and compare all tendered exhibits against the court's codified canons:

1. **Exhibit Materialization:** Resolves exhibit discovery directives (expanding directory recursion roots, matching globs against workspace checkout into concrete file exhibits).
2. **State Precondition Verification:** Evaluates `exists:` path patterns against the Target File Tree to ensure baseline environment dependencies exist before admitting candidate canons.
3. **Subordination & Scope Containment:** Enforces monorepo boundaries, ensuring scoped canons evaluate strictly within their enclosing `<scope>/`.
4. **Workspace Policy Filtering:** Loads `<scope>/.canons/policy-chains.yaml` declarative policy files via the shared policy engine ([`../policy.md`](../policy.md)) and filters `(canon, exhibit)` pairs through an ordered, first-match-wins, nearest-scope-first `canon-policy-chain:` allow/deny chain.
5. **Two-Sided Mutual Pruning:**
   - **Prunes Inapplicable Canons:** Canons with unmet `exists` preconditions, policy denials, or zero matching surviving exhibits are dropped $\implies$ `candidate_canons`.
   - **Prunes Un-inspected Exhibits:** Exhibits not inspected or triggered by any surviving candidate canon are dropped $\implies$ `active_exhibits` (preserving context-window hygiene).

- **Imperative Verb:** `discover`
- **Court Clerkship Role:** Exhibit materialization, precondition verification, scope containment, candidate canon identification, and mutual exhibit pruning.
- **Metric Pair:** N/A (Deterministic multi-plane intersection).

---

## 2. Dependencies & Prerequisites (`core`)

```mermaid
flowchart LR
    subgraph Inputs["Inputs"]
        Intake["intake (or --caseload)<br/><code>.intake</code>"]
        Params["Stage Flags<br/><i>(--all-canons, --canon, --standard-canons / --no-standard-canons)</i>"]
    end

    Intake --> Discover["discover<br/><b>(Current Node)</b><br/><code>.discovery</code>"]
    Params --> Discover

    Discover --> Validate["validate<br/><i>(Filing Feeder)</i><br/><code>.validation</code>"]
    Discover -. "standalone CLI" .-> DiscoveryReport["Discovered Canons Table<br/><i>(Matched triggers & exhibits, Exit 0)</i>"]
    Discover -. "candidate_canons is empty" .-> FastExit["Fast Exit (No-op 0)<br/><i>Prunes validate &amp; Adjudication Track</i>"]

    style Discover fill:#1f6feb,stroke:#58a6ff,stroke-width:2px,color:#fff
    style DiscoveryReport stroke-dasharray: 5 5
    style FastExit stroke-dasharray: 5 5
```

- **Direct Prerequisites:** `intake` ([Filing Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track); requires parsed target paths, diffs, or scope in `caseload.intake`, OR receives plenary `--all-canons` flag).
- **Transitive Prerequisites:** None (short-circuits before `validate` and the [Adjudication Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) when `candidate_canons` is empty).
- **Incoming Caseload:** Requires `caseload.intake` to be present (unless executing with `--all-canons`).

---

## 3. Caseload Contribution & Data Plane Constraints

### Caseload Delta
`discover` populates the `.discovery` namespace on the cumulative `Caseload` envelope with the resolved target scope and candidate canon intersection records:

- **Discovery Mode & Target Files:** Records the active discovery `mode` (`"triggered"` vs. `"all-canons"`) and the resolved list of repository-relative `target_files` materialized from `.intake` directives and diffs.
- **Loaded Universe Count (`universe_count`):** Optional count of total canons loaded across all active realms (`local` + `standard:` + `extended:` + `inline:`) after CLI realm and selector filtering (`--canon`, `--no-standard-canons`, `--canon-name`) and **before** workspace policy chains. Omitted when absent on legacy caseloads to preserve backward-compatible deserialization.
- **Active Statutory Corpus Count (`corpus_count`):** Optional count of policy-considered (active) canons eligible under `<scope>/.canons/policy-chains.yaml` (explicitly CLI-selected `--canon` and `inline:` canons, `extended:` canons matched by an `allow` rule—unconditional or `exhibits:`-scoped—before any unconditional `deny` in at least one discovered scope chain, and default-on `local`/`standard:` canons not unconditionally denied across all applicable scopes), prior to path/diff trigger and precondition pruning. Both `universe_count` and `corpus_count` remain invariant across PRs on the same repository and binary, guaranteeing `candidates <= corpus_count` so downstream `report` untriggered counts (`corpus_count - candidates`) are never inflated by unenabled `extended:` packs or unconditionally denied standard canons. Omitted when absent on legacy caseloads.
- **Discovered Policy Files (`policy_files`):** Optional stably sorted list of workspace-relative paths of discovered `<scope>/.canons/policy-chains.yaml` policy files in deterministic lexicographical order (omitted when no policy files are present).
- **Discovered File-Type Catalog Files (`file_type_files`):** Optional stably sorted list of workspace-relative paths of discovered `<scope>/.canons/file-types.yaml` scoped file-type catalogs in deterministic lexicographical order (omitted when no workspace file-type catalogs are present).
- **Discovered Semantic-Class Catalog Files (`semantic_class_files`):** Optional stably sorted list of workspace-relative paths of discovered `<scope>/.canons/semantic-classes.yaml` scoped semantic-class catalogs in deterministic lexicographical order (omitted when no workspace semantic-class catalogs are present).
- **Candidate Canons (`candidate_canons`):** Stably sorted list of discovered canon file paths or qualified realm references (e.g. `.canons/...`, `standard:...`, `extended:...`, `inline:...`, `<pack>:...`) whose state preconditions (`exists:`), path `trigger-policy-chain:`, required `inspect:` planes, and resolved `<scope>/.canons/policy-chains.yaml` policy rules admit the canon (or the policy-active repository corpus when `mode` is `"all-canons"`).
- **Inline Canons (`inline_canons`):** Optional deterministic map (`BTreeMap<String, String>`, omitted when empty) from ephemeral `inline:<name>` source references to their raw Markdown source text, enabling downstream stages resuming via `--caseload` to rehydrate inline canons without disk files and keeping archived `caseload.json` records forensically self-contained.
- **Retained Active Exhibits (`active_exhibits`):** The pruned subset of materialized exhibits (`files`, `pr_title`, `pr_body`, `commit_messages`, `linked_issues`) triggered or inspected by at least one surviving candidate canon.
- **Trigger Intersection Map (`triggers_join`):** Deterministic mapping from each candidate canon identifier to the specific matched target file paths and inspected exhibit planes that activated it.

### Data Plane & Domain Short-Circuit Invariants
1. **Envelope Immutability & Deterministic Ordering:** Executing `discover` enriches `.discovery` without mutating upstream `.intake` records, maintaining `target_files`, `policy_files`, `file_type_files`, `semantic_class_files`, `candidate_canons`, `active_exhibits.files`, and `triggers_join` keys in deterministic lexicographical order.
2. **Trust Boundary (`--workspace-state base`):** Under `--workspace-state base` (e.g., GitHub Actions `pull_request_target`), `<scope>/.canons/policy-chains.yaml`, `<scope>/.canons/file-types.yaml`, and `<scope>/.canons/semantic-classes.yaml` files are always read strictly from the trusted workspace checkout on disk and are never patched from `.intake.diffs` (see [`../policy.md` §3](../policy.md#3-scoped-discovery-containment--trust-boundaries)).
3. **Diagnostic Warning Isolation:** Non-fatal warnings for ignored nested `policy-chains.yaml`, `file-types.yaml`, or `semantic-classes.yaml` files inside `.canons/` subdirectories (e.g., `.canons/security/policy-chains.yaml`, `.canons/security/file-types.yaml`, `.canons/security/semantic-classes.yaml`) are emitted to diagnostic/telemetry output (`stderr` / `--log-file`) without mutating the `Caseload` envelope.
4. **Mutual Pruning & Token Hygiene:** Any tendered exhibit not referenced by a surviving candidate canon is excluded from `active_exhibits`, guaranteeing that downstream heuristic stages never serialize un-inspected files or metadata into model prompts.
5. **Empty Candidate Short-Circuit:** If `candidate_canons` is empty (`[]`), the engine attaches the empty `.discovery` record and halts downstream cascade execution immediately with a clean pass, bypassing provider configuration and spending zero tokens.

---

## 4. Process & Domain Logic (`core`)

1. **Exhibit Materialization:** Resolves exhibit discovery directives from `caseload.intake` (e.g. expanding directory recursion roots and matching target glob patterns against workspace checkout into concrete file exhibits).
2. **Plenary Canon Discovery (`--all-canons`):** When `all_canons: true` is passed (via `--all-canons`), path trigger intersection is bypassed. Every discoverable canon in the workspace that survives unconditional `<scope>/.canons/policy-chains.yaml` policy rules (rules with omitted `exhibits:`) is placed directly into `candidate_canons` with `mode: "all-canons"`. This establishes the active statutory corpus for downstream `validate --all-canons` (Facial Codex Review).
   - **Two Hemispheres Invariant:** `--all-canons` operates exclusively on the *governing rule packs*, distinct from `--all-targets` (in `intake`), which operates on the *subject-matter codebase*.
3. **Canon Corpus Enumeration & Sourcing:** Discovers all candidate canons across active realms:
   - **Local Workspace Canons:** Discovered via the default pattern `**/.canons/**/*.canon.md`, retaining workspace-relative file paths while ignoring non-canon documents (such as `.canons/README.md`, `.canons/AGENTS.md`, `.canons/policy-chains.yaml`, `.canons/file-types.yaml`, and `.canons/semantic-classes.yaml`).
   - **Embedded Standard Canons (`standard:`):** Curated `standard:<domain>/<stem>` canons compiled directly into the binary are loaded and default-on alongside local workspace canons (unless disabled via `--no-standard-canons`, or omitted by default when an inline canon is supplied without explicit `--canon` / `--standard-canons` / `--all-canons`).
   - **Embedded Extended Opt-In Canons (`extended:`):** Curated first-party `extended:<domain>/<stem>` canons compiled directly into the binary alongside `canons/standard/` (with strictly disjoint domain names) are loaded into the canon universe but **disabled by default** (falling through to implicit `deny` in `canon-policy-chain:`). They activate only when matched by an explicit `allow: "extended:..."` rule in `<scope>/.canons/policy-chains.yaml` or explicitly targeted via CLI `--canon extended:...`. Solo `--canon-name` invocations remain isolated to the inline canon and do not pull in policy-enabled `extended:` canons.
   - **Ephemeral Inline Canons (`inline:`):** An ad-hoc `inline:<name>` canon supplied via `--canon-name <NAME>` (with optional `--canon-body <TEXT>` or `--canon-body-file <PATH|->`) is parsed in-memory with standard frontmatter defaults (`trigger-policy-chain: [{ allow: all }]`, `inspect: ["file_text", "pr_title?", "pr_body?"]`). When supplied without explicit `--canon`, `--standard-canons`, or `--all-canons`, discovery evaluates *only* the inline canon; combining it with explicit `--canon` or `--standard-canons` composes additively. Explicitly supplied inline canons bypass `<scope>/.canons/policy-chains.yaml` `deny` rules, matching `--canon` precedence.
   - **Virtual Reference Isolation:** Embedded `standard:*`, embedded `extended:*`, and ephemeral `inline:*` references are loaded strictly into the canon corpus and are never inserted into the workspace file tree (`existing_files`), preventing virtual keys from polluting `exists:` preconditions or `--all-targets` filings.
   - **Cross-Realm Coexistence (`SPEC.md` §6.2):** Local workspace canons, `standard:*` canons, `extended:*` canons, and `inline:*` canons are disambiguated by their source-qualified references and co-exist without shadowing or colliding even when they share a derived `id`.
   - **Realm-Aware `--canon` Filtering:** Explicit `--canon` selectors support workspace paths/globs as well as `standard:` and `extended:` selectors (exact references like `standard:cli/<stem>` or `extended:readme-authoring/<stem>`, bare domain prefixes like `standard:cli` or `extended:readme-authoring`, and globs like `standard:security/**` or `extended:**`).
4. **Workspace Policy Evaluation (`canon-policy-chain:`):** Consumes the shared workspace policy engine ([`../policy.md`](../policy.md), [`SPEC.md` §7](../../../SPEC.md#7-workspace-policy-chains-canonspolicy-chainsyaml)) to load and validate direct `<scope>/.canons/policy-chains.yaml` files (recording discovered paths on `caseload.discovery.policy_files` and warning on ignored nested files under `.canons/`):
   - Evaluates `(canon, exhibit)` pairs through `canon-policy-chain:` nearest-scope-first (`all`, `default`, `standard:<path-or-glob>`, `extended:<path-or-glob>`, `parents:<path-or-glob>`, and `<scope>/.canons/`-relative `<path-or-glob>` selectors, with optional scope-relative `exhibits:` filters). Unmatched `local` and `standard:` canons fall through to implicit `allow`; unmatched `extended:` canons fall through to implicit `deny`. For metadata-only filings and `--all-canons`, evaluation anchors at the canon's own scope (repository root for global, `standard:*`, and `extended:*` canons).
   - Applies CLI precedence: explicit `--canon <selector>` flags override `policy-chains.yaml` `deny` rules and default-off `extended:` suppression for the targeted canon(s); `--no-standard-canons` excludes `standard:*` canons only (without suppressing explicitly enabled `extended:` canons); `--standard-canons` remains the corpus-loading toggle and does not bypass `policy-chains.yaml` `deny` rules.
5. **Monorepo Subordination & Scope Containment:** Enforces strict boundary encapsulation:
   - Global canons in `.canons/**` apply repository-wide.
   - Scoped canons located in `<scope>/.canons/**` automatically inherit an implicit `<scope>/**` boundary:
     - Scoped canons are never evaluated against files outside `<scope>/`. If zero modified target files reside in `<scope>/`, the canon is excluded from candidates.
      - All declared paths and glob patterns in `trigger-policy-chain:`, `exists:`, and `references:` are evaluated strictly relative to `<scope>/`. Any pattern attempting directory traversal superior to `<scope>/` (e.g. `../`) or using a leading `/` is rejected as a validation error.
      - Scoped canons requiring files outside `<scope>/` must be hoisted to a parent `.canons/` directory.
6. **State Precondition Verification (`exists:`):** Evaluates declared `exists:` path patterns against the **Target File Tree** representing the final state being tested (PR `HEAD` commit in CI, filesystem working directory in local CLI, or speculative plan in dry-run modes):
   - All patterns in `exists:` MUST match at least one file present in the Target File Tree. If any pattern matches zero files, the canon is skipped / pruned with a diagnostic notice.
   - For scoped canons, `exists:` preconditions are evaluated strictly against the Target File Tree within `<scope>/`.
7. **Trigger Policy Evaluation & Short-Circuit File-Type / Content Riders (`trigger-policy-chain:`):** Evaluates each candidate canon's ordered `allow`/`deny` `trigger-policy-chain:` top-to-bottom (first-match-wins, implicit trailing `deny: all` when declared, default `allow: all` when omitted) against in-scope target files:
   - Evaluation short-circuits strictly in cost order: path glob → declarative `file-type:` policy chain (resolved per canon scope per [`../policy.md` §6](../policy.md#6-declarative-built-in-file-type-catalog--role-traits): static path/filename/extension globs first, lazy cached 8 KiB `#!` shebang peek or `content-class:` sniff when declared, full UTF-8 scan only when needed) → `match-shebang:` (lazy cached 8 KiB line-1 `#!` peek) → `content-class:` (`text` | `binary` lazy cached 8 KiB byte sniff) → full post-patch UTF-8 content scan for `match-str:` (case-sensitive UTF-8 / RFC 3629 literal substring) or `match-regex:` (RE2 / Rust `regex` linear-time finite-automaton syntax per [`../policy.md` §1](../policy.md#1-architectural-role--cross-cutting-scope) and [`SPEC.md` §4.2.3](../../../SPEC.md#42-deterministic-derivation-rules)), reconstructed in memory via the best-effort diff overlay under `--workspace-state base` per [`../exhibits.md` §3](../exhibits.md#3-workspace-state--in-memory-patch-overlay) → lazy `semantic-class:` deferral (when evaluation reaches an entry with `semantic-class:`, `discover` resolves deterministically if all reachable post-entry outcomes share the same polarity, and otherwise provisionally admits the `(canon, exhibit)` pair for lazy discriminative resolution in [`classify`](classify.md)).
   - Non-scannable files (`Deleted` files, binary/non-UTF-8 files for content riders, missing files on workspace-absent diff replays, and files exceeding the internal content-scan size ceiling for content riders) deterministically evaluate as non-matching without failing discovery.
8. **Bipartite Exhibit Matching (Required vs. Optional Exhibits):** Enforces the exhibit-plane availability contract defined in [`SPEC.md` §4.2](../../../SPEC.md#42-deterministic-derivation-rules):
   - **File-Exhibit Planes (`file_text` vs. `diff`):** `file_text` is satisfied whenever at least one target file matches `trigger-policy-chain:` (via `.intake.diffs` or static snapshot target paths). `diff` is satisfied strictly when at least one matched file is present in `.intake.diffs`; on snapshot filings (`.intake.diffs` empty), canons declaring required `diff` are pruned at zero tokens. On mixed filings combining diffs and non-diff target paths, canons inspecting `diff` without `file_text` retain only matched diff paths (and restrict deferred `pending_semantic_classes` to those retained paths), whereas canons inspecting `file_text` retain all matched paths.
   - **Required Planes (Default, e.g. `file_text`, `diff`, `pr_body`):** Evaluated strictly. A canon is pruned unless all of its declared required exhibit planes are satisfied in the intake filing.
   - **Optional Planes (`?` Suffix, e.g. `pr_title?`, `pr_body?`):** Evaluated opportunistically. If present on `caseload.intake`, they are retained as active exhibits for the canon; if absent (such as in local CLI diff-only or snapshot audits), their absence never causes the canon to be pruned.
   - **Default Frontmatter Ergonomics:** Canons with omitted `inspect` frontmatter default to `["file_text", "pr_title?", "pr_body?"]`, so zero-frontmatter canons apply seamlessly to both delta diffs and static snapshot runs while remaining pruned on metadata-only filings.
9. **Two-Sided Mutual Pruning & Token Hygiene:**
   - **Inapplicable Canons Pruned:** Any canon denied by workspace policy, whose `exists:` preconditions are unmet, whose surviving `trigger-policy-chain:` admits 0 file exhibits after policy filtering, or whose required `inspect:` exhibit planes are unsatisfied is dropped $\implies$ `candidate_canons`.
   - **Un-inspected Exhibits Pruned:** Any tendered exhibit (file path, `pr_title`, `pr_body`, etc.) that is neither triggered nor inspected by any surviving candidate canon is dropped $\implies$ `active_exhibits`. Downstream screening (`docket`) and adjudication (`audit`) will never serialize un-inspected exhibits into model prompts.
10. **Join Calculation:** Computes `triggers_join` mapping each candidate canon to the specific active exhibits that activated it.

---

## 5. Driving Adapter: CLI

The CLI exposes `discover` as an imperative subcommand:

```bash
# Evaluate discovery on in-flight diff stream:
git diff origin/main | canon-clerk discover --diff -

# Enumerate all active canons across the repository corpus:
canon-clerk discover --all-canons

# Inspect all shipped opt-in extended packs:
canon-clerk discover --all-canons --canon 'extended:**'

# Evaluate discovery against an upstream Caseload:
canon-clerk discover --caseload caseload-1.json --json

# Predicate mode (-q):
git diff origin/main | canon-clerk discover -q -
```

### CLI Flags & Options
- `--all-canons`: Discovers and compiles all **active** canons (local workspace canons, embedded `standard:*` canons unless `--no-standard-canons` is set, and policy-enabled `extended:*` canons, respecting `.canons/policy-chains.yaml`) into `candidate_canons`, bypassing path/diff trigger matching.
- `--standard-canons` / `--no-standard-canons`: Include (default) or exclude embedded `standard:*` canons only (does not suppress explicitly enabled `extended:*` canons; use `--canon '.canons/**'` to restrict strictly to local workspace canons). Positive-polarity toggle cascading across `discover`, `validate`, `apprise`, `docket`, `admit`, `vet`, and `audit`.
- `-q, --quiet`: Predicate mode. Suppresses stdout and indicates match presence via exit code.
- `--canon <path|glob>`: Explicitly restrict candidate canons to a specific subset (workspace paths/globs, `standard:` references/prefixes/globs, or `extended:` references/prefixes/globs), overriding workspace policy `deny` rules and default-off `extended:` suppression.
- `--canon-name <name>`: Evaluate an ephemeral `inline:<name>` canon without writing files to disk (optional `.canon.md` suffix stripped; evaluates only the inline canon unless combined with explicit `--canon`, `--standard-canons`, or `--all-canons`).
- `--canon-body <text>`: Optional inline Markdown body (with optional YAML frontmatter) for `--canon-name`; mutually exclusive with `--canon-body-file`.
- `--canon-body-file <path|->`: Read the inline canon Markdown body from a file or `-` for stdin; requires `--canon-name` and is mutually exclusive with `--canon-body`.
- `--format <stylish|json|compact>`: Formats matched canons and triggering files.
- `--caseload <path|->`: Ingests upstream Caseload JSON.
- `--output-caseload <path>`: Writes cumulative `Caseload` JSON to disk independently of terminal stdout.
- `--json`: Emits enriched Caseload JSON to stdout.

### CLI Exit Codes
- **0:** Candidate canons matched and discovery attached (or `--all-canons` enumerated).
- **0 (Short-Circuit):** Zero candidate canons matched from diff stream; logs summary and exits immediately.
- **1 (Predicate Mode `-q`):** Exits 1 if zero candidate canons matched.
- **2:** Usage error, missing input source (naked invocation), invalid glob syntax, or malformed/invalid `<scope>/.canons/policy-chains.yaml` (YAML parse error, unrecognized or runtime credential/provider/budget keys, invalid rule entry, or `../` traversal).
