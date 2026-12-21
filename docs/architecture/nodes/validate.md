# Statutory Rule Linter (`validate`)

**Status:** Authoritative Architectural Standard  
**Core Domain Engine:** Caseload Domain Engine  
**Driving Adapter:** CLI (`validate`)

---

## 1. Domain Concept & Role (`core`)

`validate` serves as the **Statutory Validity Gate** of the pipeline. In the court clerkship taxonomy, it represents the clerk reviewing submitted legal statutes and citations to verify that the law is correctly codified, has not suffered textual corruption, and conforms to jurisdictional formatting standards before being cited in court.

- **Imperative Verb:** `validate`
- **Court Clerkship Role:** Pre-flight linting and AST verification of canon rule files.
- **Metric Pair:** N/A (Deterministic static analysis).

---

## 2. Dependencies & Prerequisites (`core`)

```mermaid
flowchart LR
    subgraph Inputs["Inputs"]
        Discover["discover (or --caseload)<br/><code>.discovery</code>"]
        Params["Stage Flags<br/><i>(--max-warnings)</i>"]
    end

    Discover --> Validate["validate<br/><b>(Current Node)</b><br/><code>.validation</code>"]
    Params --> Validate

    Validate --> Docket["docket<br/><i>(Adjudication Track)</i><br/><code>.docket</code>"]
    Validate --> Apprise["apprise<br/><i>(Advisory Track)</i><br/><code>.apprisal</code>"]
    Validate -. "standalone CLI" .-> ValidReport["Validation Report<br/><i>(Clean AST & schemas, Exit 0)</i>"]
    Validate -. "has_errors == true" .-> Abort["Diagnostics & Abort<br/><i>(Exit 1, blocks token spend)</i>"]

    style Validate fill:#1f6feb,stroke:#58a6ff,stroke-width:2px,color:#fff
    style ValidReport stroke-dasharray: 5 5
    style Abort stroke-dasharray: 5 5
```

- **Direct Prerequisites:** `discover` (validates `caseload.discovery.candidate_canons` and discovered `caseload.discovery.policy_files`).
- **Transitive Prerequisites:** `intake`.
- **Topological Invariant:** `validate` does not maintain alternate roots or bypass `discover`. Instead, `discover` provides the candidate set:
  - **Facial Codex Review:** When invoked with `--all-canons`, `discover` populates `candidate_canons` with all repository canons.
  - **As-Applied Targeted Review:** When invoked with a diff or file paths, `discover` populates `candidate_canons` via trigger glob matching.
- **Incoming Caseload:** Strictly requires `caseload.discovery` to be present.

---

## 3. Caseload Contribution & Data Plane Constraints

### Caseload Delta
`validate` populates the `.validation` namespace on the cumulative `Caseload` envelope with deterministic static analysis results for all candidate canons, discovered workspace policy files, and `.canons/` directory-hygiene findings:

- **Per-Subject Validation Metadata (`results`):** A deterministic map keyed by validated subject identifier (candidate canon identifier, `<scope>/.canons/policy-chains.yaml` path, or stray workspace file path) recording each subject's `kind` (`"canon"`, `"policy"`, or `"workspace_file"`), overall `result` (`"pass"` or `"fail"`), `warning_count`, `error_count`, and structured `diagnostics`. Tagging each entry with `kind` preserves strictly accurate canon and policy-file counts while keeping a single map for diagnostics, `--max-warnings`, and all output renderers.
- **Line-and-Column Diagnostics (`CodeAnnotation`):** Each diagnostic entry pinpoints the target `path`, 1-based line span (`start_line`, `end_line`), optional column span (`start_column`, `end_column`), severity `annotation_level` (`"failure"`, `"warning"`, `"notice"`), diagnostic `message`, and optional rule `title`.
- **Aggregate Error Flag (`has_errors`):** Boolean summary indicating whether any evaluated subject produced one or more validation errors (or exceeded `--max-warnings`).

### Data Plane & Domain Error Invariants
1. **Envelope Immutability & Deterministic Ordering:** Executing `validate` enriches `.validation` without mutating upstream `.intake` or `.discovery` namespaces, maintaining `results` keys and diagnostic lists in deterministic order.
2. **Pre-Flight Fail-Fast Gate (`has_errors == true`):** When `has_errors` is true, the engine records the complete set of `diagnostics` on `.validation` and aborts downstream cascade execution immediately (exit code `1`) before resolving provider credentials (`configure`) or spending model tokens.

---

## 4. Process & Domain Logic (`core`)

1. **Candidate Intake:** Extracts `candidate_canons` and discovered `policy_files` from `caseload.discovery` (populated upstream either via path-trigger discovery or plenary `--all-canons` discovery).
2. **AST Parsing:** Parses Markdown AST and YAML frontmatter blocks.
3. **Static Rule Verification:**
   - **Frontmatter Schema & Extensions:** Validates YAML types (`id`, `title`, `trigger-policy-chain`, `exists`, `inspect`, `tags`, `references`), validates `trigger-policy-chain` entry syntax (including rejecting misplaced modifier prefixes inside `allow:` / `deny:` path selectors per [`SPEC.md` §4.2.3](../../../SPEC.md#42-deterministic-derivation-rules)), canonical `file-type:` and `semantic-class:` qualifiers against each canon scope's resolved catalogs ([`../policy.md` §6](../policy.md#6-declarative-built-in-file-type-catalog--role-traits), failing fast on unknown/empty slugs with curated alias hints, edit-distance suggestions, and scope-visibility notes for slugs defined only in non-visible workspace scopes), mutually exclusive `match-str:` (UTF-8 / RFC 3629 literal substring) / `match-regex:` (RE2 / Rust `regex` linear-time finite-automaton grammar per [`../policy.md` §1](../policy.md#1-architectural-role--cross-cutting-scope)) content riders (non-empty strings/lists and valid regex syntax), non-emptiness, and reachable `allow:` entries (`valid-trigger-policy-chain`), flags duplicate keys (`duplicate-frontmatter-keys`), and warns on unrecognized keys (`no-unrecognized-keys`) while exempting `x-*` extension keys with a non-empty suffix per `SPEC.md` §4.3.
   - **Frontmatter Glob & Trigger-Chain Hygiene:** Checks `exists`, `references`, and adjacent same-polarity runs with compatible `file-type:` and content riders within `trigger-policy-chain` for uncollapsed sibling extension globs (`prefer-brace-alternation`), post-expansion duplicate globs (`no-duplicate-globs`), catch-all and `file-type` tag-hierarchy/extension-glob subsumed entries (`no-subsumed-globs`), and unreachable `trigger-policy-chain` entries following an unqualified catch-all (`all` / `**/*`). Additionally warns when a `trigger-policy-chain:` begins with an unqualified catch-all `allow` (`no-redundant-default-trigger-chain`, since omitting `trigger-policy-chain` already defaults to `[{ allow: all }]` per `SPEC.md` §4.2.3) or uses bare `"**"` / `"**/*"` instead of the canonical `all` sentinel (`prefer-all-sentinel`).
   - **Workspace Policy-Chain Verification (`policy-chains.yaml`):** Evaluates discovered `<scope>/.canons/policy-chains.yaml` files (`caseload.discovery.policy_files`, read from `WorkspaceSnapshot.policy_files` with zero direct filesystem I/O) and records each evaluated file in `.validation.results` with `kind: "policy"` and 1-based line coordinates for:
     - `unreachable-policy-entry` (warning): flags `canon-policy-chain:` entries strictly shadowed by an earlier entry in the same file (following unconditional `deny: all`, `default` shadowing `local`/`standard:`/`parents:` but not `extended:`, `standard:<pattern>` following unconditional `standard:**`, `extended:<pattern>` following unconditional `extended:**`, or identical selector with subsumed/identical `exhibits:`), as well as `survey-context-chain:` entries shadowed by an earlier unconditional catch-all or duplicate pattern.
     - `root-parents-selector-noop` (warning): flags `parents:<path-or-glob>` selectors in root `.canons/policy-chains.yaml`, where no enclosing ancestor scope exists.
     - `unmatched-standard-selector` / `unmatched-extended-selector` (warning): flags valid `standard:` or `extended:` selectors in `canon-policy-chain:` that match zero canons in their respective embedded registries (including cross-realm sibling-domain remediation; see [`../policy.md` §4](../policy.md#4-fail-fast-validation-contract)).
     - `prefer-all-sentinel` (warning): flags bare `"**"` / `"**/*"` catch-alls in `survey-context-chain:` in favor of the canonical `all` sentinel.
   - **Scope Containment Verification:** Enforces that scoped canons located in `<scope>/.canons/**` do not attempt directory traversal (e.g. `../`) or declare leading-`/` absolute paths or paths superior/external to `<scope>/` in `trigger-policy-chain:`, `exists:`, or `references:`.
   - **RFC 2119 Formulations:** Verifies normative keyword usage (`MUST`, `SHOULD`, etc.) in uppercase.
   - **Canon Naming, Filenames & ID Standards:** Enforces lowercase ASCII kebab-case filenames (`kebab-case-filenames`), invariant slug naming conventions (`no-negated-file-stems`, `no-negated-ids`, `id-matches-filename`), non-empty canonical `id` derivation from file stems, and realm-and-scope `id` uniqueness (`(source_kind, scope, id)`), preserving `SPEC.md` §6.2 cross-realm coexistence without false `duplicate-canon-id` collisions.
   - **Directory Hygiene & Reference Integrity:** Evaluates purely against `WorkspaceSnapshot.existing_files` (zero direct filesystem I/O) to flag non-`.md` files under `**/.canons/**` other than direct `<scope>/.canons/policy-chains.yaml`, `<scope>/.canons/file-types.yaml`, and `<scope>/.canons/semantic-classes.yaml` files (`no-non-canon-files`, recorded with `kind: "workspace_file"`), dead `references:` patterns matching zero workspace files (`valid-reference-targets`), and relative workspace Markdown links in canon body prose omitted from `references:` (`links-declared-in-references`).
   - **Rule Atomicity:** Ensures single-rule cohesion; flags compound invariants (`rule-atomicity`).
   - **Directive Headers & Casing:** Validates `Exception`, `Precedent`, `Rationale`, and `Remediation` directive blocks for blank payloads (`blank-directive`), duplicate single-occurrence directives (`duplicate-directive`), canonical capitalized casing (`valid-directive-casing`), and deprecated legacy `Guidance:` / `Supplement:` directives (`no-deprecated-directive`).
4. **Diagnostic Assembly:** Assembles structured warnings and errors per canon into precise line-and-column `CodeAnnotation`s (e.g. YAML parse errors, lowercase RFC 2119 keyword locations, unclosed directives).

---

## 5. Driving Adapter: CLI

The CLI exposes `validate` as an imperative subcommand:

```bash
# Validate full repository canon corpus (Codex Audit):
canon-clerk validate --all-canons

# Validate an ephemeral inline canon directly (no target files required):
canon-clerk validate --canon-name no-eval --canon-body "Code MUST avoid dynamic eval()."

# Validate candidate canons triggered by in-flight diff stream:
git diff origin/main | canon-clerk validate --diff -

# Validate candidates on an existing Caseload:
canon-clerk validate --caseload caseload-2.json --json
```

### Missing Input Source Guard (Naked Invocation)
Invoking `canon-clerk validate` naked with zero sources (no diff, no target files, and no `--all-canons` flag) fails fast with exit code `2` (Usage Error) and prints actionable guidance:
```text
error: No filing source or canon scope provided for validate.
  Hint: Pass '--all-canons' to validate the entire repository corpus,
        or provide a diff ('--diff -') or target files to validate triggered canons.
```

### CLI Output Modes & GitHub Actions Integration
- **Default (`stylish`):** Emits the `Validation Summary (PASS/FAIL)` header with aggregate evaluated canon count (`kind: "canon"`), optional policy-file count (`kind: "policy"`, shown when non-zero), error count, and warning count, followed by per-subject detail rows and indented line/column diagnostics **strictly for subjects with validation errors or warnings** (omitting warning rows and warning-only subjects when `--quiet` is active, and expanding clean `[pass]` rows only when `-v` / `--verbose` is active without `--quiet`).
- **`compact`:** Emits deterministic tab-separated `<path>\t<line>:<col>\t<level>\t<title>\t<message>` diagnostic lines strictly for validation errors and warnings (omitting warnings under `--quiet`, and exiting `0` with empty `stdout` when zero diagnostics are emitted).
- **GitHub Actions (CI Mode):** When executing in GitHub Actions (auto-detected via `GITHUB_ACTIONS=true` or `--format github`), emits native GitHub Actions workflow command annotations:
  ```text
  ::error file=.canons/security/rule.canon.md,line=14,col=5,title=RFC 2119 Violation::Normative keyword 'must' must be uppercase 'MUST'.
  ```
  and appends the validation summary to `$GITHUB_STEP_SUMMARY`.
- **`json` / `--json`:** Emits the complete cumulative `Caseload` JSON containing structured `results` and `diagnostics` across all evaluated candidate canons.

### CLI Flags & Environment
- `--all-canons`: Validates all active canons (local workspace `.canons/**` and embedded `standard:*` canons unless `--no-standard-canons` is set) by directing discovery to yield the full corpus.
- `--standard-canons` / `--no-standard-canons`: Include (default) or exclude embedded `standard:*` canons.
- `--max-warnings <n>`: Warning threshold before triggering non-zero exit code.
- `--format <stylish|json|compact|github>`: Output formatting choice (defaults to `github` when `GITHUB_ACTIONS=true`).
- `-q` / `--quiet`: Suppress warnings and non-essential output.
- `-v` / `--verbose` (`CANON_CLERK_VERBOSE`), `--log-file <PATH>` (`CANON_CLERK_LOG_FILE`): Global diagnostic progress and structured JSONL telemetry stream options; in `--format stylish`, `-v` additionally expands clean `[pass]` per-canon rows on `stdout` (unless `--quiet` is set).
- `--caseload <path|->`: Ingests upstream Caseload.
- `--output-caseload <path>`: Writes cumulative `Caseload` JSON to disk independently of terminal stdout (ideal for CI workflow artifact archiving).
- `--json`: Emits cumulative `Caseload` JSON to stdout.

### CLI Exit Codes
- **0:** All evaluated candidate canons pass static linting (or 0 candidate canons matched from diff).
- **1:** Validation errors detected, or warnings exceed `--max-warnings`.
- **2:** Usage error, missing input source (naked invocation), or file access failure.
