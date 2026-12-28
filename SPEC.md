# Canon Format Specification

**Document Status:** Living Standard  
**Authority:** Normative definition governing Canon Clerk reference implementation parser, screener, and auditor implementations.

---

## 1. Scope & Conformance

### 1.1 Purpose
This specification defines the syntax, schema, and metadata derivation rules for **canons**—declarative, source code or repository change rules stored in `.canons/` directories that are semantic, atomic, falsifiable, bounded, grounded, salient, and correctable.

### 1.2 Conformance Terminology
The key words "MUST", "MUST NOT", "REQUIRED", "SHALL", "SHALL NOT", "SHOULD", "SHOULD NOT", "RECOMMENDED", "NOT RECOMMENDED", "MAY", and "OPTIONAL" in this document are to be interpreted as described in BCP 14 [[RFC 2119](https://www.rfc-editor.org/rfc/rfc2119)] [[RFC 8174](https://www.rfc-editor.org/rfc/rfc8174)] when, and only when, they appear in all capitals, as shown here.

### 1.3 Core Principles
1. **Zero Barrier to Entry:** Even an empty file with a `.canon.md` extension MUST be treated as a fully valid, enforceable canon.
2. **Progressive Disclosure:** Advanced optimizations (deterministic path filtering via `trigger-policy-chain:`, custom inspection scopes, and structured rubrics) are strictly OPTIONAL.
3. **Progressive Canon Anatomy:** Canons scale along an intuitive cognitive architecture:
   * **What (The Invariant):** The boundary condition that MUST be true (formulated using RFC 2119 keywords).
   * **When (Permissible Deviations — `Exception`):** Strict, verifiable conditions under which an invariant violation is waived.
   * **Which (Authoritative Citations — `Precedent`):** External standards, formal specifications, or canonical literature anchoring the rule.
   * **Why (Explanatory Reasoning — `Rationale`):** The underlying engineering rationale or Chesterton's Fence explaining why the invariant exists (only when non-obvious).
   * **How (Remediation):** Actionable contributor remediation instructions detailing how to achieve compliance upon failure (only when non-obvious).

While conforming canons require only the "What", mature canons naturally compose these anatomical directives as needed.

### 1.4 Conforming Canon Attributes
> **Canon:** *(n)*. A source code or repository change rule that is: **semantic**, **atomic**, **falsifiable**, **bounded**, **grounded**, **salient**, and **correctable**.

A _conforming_ canon embodies the following attributes:
1. **Semantic:** A canon MUST govern architectural intent, conventions, or domain policies that cannot be evaluated purely deterministically by an AST parser or regular expression. Constraints verifiable via static analysis are forbidden.
2. **Atomic:** A canon MUST address a single cohesive invariant to prevent compound evaluation flakiness. Branching invariant clauses are forbidden.
3. **Falsifiable:** A canon MUST define a testable, binary condition of violation. Unfalsifiable or purely aspirational assertions are forbidden.
4. **Bounded:** A canon MUST demarcate its applicability via explicit directory scoping, require path patterns, trigger path patterns, inspection context, or verified exception conditions.
5. **Grounded:** A canon MUST be warranted by authoritative precedent, industry standards, or documented architectural trade-offs (Chesterton's Fence). Purely arbitrary personal preferences are forbidden.
6. **Salient:** A canon MUST maximize signal density and employ precise domain terminology tailored for an AI readership. Needless words and conversational padding are forbidden.
7. **Correctable:** A canon MUST admit a viable path to compliance, whether through explicit remediation instructions or implicit action. Inachievable invariants are forbidden.

A nominal canon file that fails to embody these attributes SHOULD still be enforced to the greatest degree possible.

---

## 2. Document Model & Syntax

### 2.1 File Encoding & Format
* A canon file MUST be a valid UTF-8 encoded text file.
* A canon file MUST use the `.canon.md` file extension.
* The body of a canon file is interpreted as CommonMark / GitHub Flavored Markdown (GFM).

### 2.2 Frontmatter Block
* A canon MAY begin with an optional YAML frontmatter block.
* If present, the frontmatter block MUST open with three hyphens (`---`) on the first line of the file and terminate with three hyphens (`---`) on a subsequent line.
* If present, the content between delimiters MUST be valid YAML mapping syntax.
* If frontmatter is omitted or empty, the entire file content is treated as the Markdown body, and all metadata fields MUST be derived according to the fallback rules in [Section 4](#4-metadata-schema--derivation-rules).

---

## 3. Sourcing, Discovery & Scoping

### 3.1 Sourcing Categories
Canons evaluate from five sourcing tiers:

1. **Local Workspace Canons:**  
   Authored directly in the subject repository (e.g. `.canons/agent-orientation/agents-md-must-be-unconditional.canon.md` or `packages/ui/.canons/prs-must-verify-accessibility.canon.md`). Identified by workspace-relative file paths, preserving native IDE link clickability and terminal editor jumps. Default-on under workspace policy fall-through.
2. **Standard Canons (`standard:`):**  
   Core standard canons shipped with a conformant implementation (e.g. `standard:canon-authoring/multi-obligation-canon-invariants-are-forbidden`). Provided out-of-the-box and default-on for instant baseline codex validation without requiring downstream repositories to re-author universal engineering rules.
3. **Extended Opt-In Canons (`extended:`):**  
   Curated, first-party canons shipped alongside `standard:` by a conformant implementation (e.g. `extended:readme-authoring/readme-must-lead-with-what-and-why`), covering opinionated, domain-specific, higher-blast-radius, or competing-school-of-thought rule packs. Unlike `standard:` canons, `extended:` canons are **disabled by default** (falling through to implicit `deny` in `canon-policy-chain:`) and are activated explicitly via `.canons/policy-chains.yaml` or CLI `--canon`. Domain names MUST be disjoint between `standard:` and `extended:` to eliminate cross-realm ambiguity.
4. **Library Canons (Rule Packs):**  
   External canon rule packs imported or linked via workspace configuration under a unique pack namespace alias (e.g. `security:auth/tokens-must-expire`). The realm prefixes `standard`, `extended`, `inline`, and `parents` are reserved and MUST NOT be bound as external pack aliases.
5. **Ephemeral Inline Canons (`inline:`):**  
   Ad-hoc canons supplied directly via CLI invocation without creating files on disk (e.g. `inline:no-eval` or `inline:security/no-eval`). Isolated from the workspace file tree (`exists:` preconditions and `--all-targets`) while still participating in standard frontmatter defaults, static `validate` linting, and `Caseload` archival.

> [!NOTE]
> **Design Precedent:** The source-qualified identifier syntax (`standard:<path>`, `extended:<path>`, `inline:<path>`, and `<pack-alias>:<path>`) follows standard precedent established by tools such as Bazel repository labels (`@repo//pkg:target`) and ESLint rule plugins (`@scope/plugin/rule-name`). Local rules preserve workspace-relative file paths to guarantee native IDE link clickability and terminal editor jumps.

### 3.2 Workspace Discovery & Scoping
Within the local workspace, discovery locates repository canons:

* **Default Discovery Pattern:** By default, canon discovery in the workspace searches for all canon Markdown files matching:
  ```text
  **/.canons/**/*.canon.md
  ```
  Non-canon files (such as `.canons/README.md`, `.canons/AGENTS.md`, and declarative policy chain files `.canons/policy-chains.yaml` governed by [Section 7](#7-workspace-policy-chains-canonspolicy-chainsyaml)) MUST be ignored by default canon discovery.
  Implementations MAY allow or use a different pattern, for example to accommodate project-specific configuration.
* **Global Canons:** Canons residing in the workspace root's `.canons/` directory are **global** and apply across the entire repository.
* **Scoped Canons (Monorepo Packages):** Canons MAY reside within subdirectories, such as monorepo packages or services:
  ```text
  packages/ui/.canons/prs-must-verify-accessibility.canon.md
  services/auth/.canons/tokens-must-expire-promptly.canon.md
  ```
  * **Scoping Rule:** A canon located in `<scope>/.canons/` automatically inherits an implicit path boundary of `<scope>/**`. Implementations MUST NOT evaluate a scoped canon against files outside its assigned `<scope>/`.
  * **Subordination & Scope Containment:** A scoped canon MUST NOT refer to or in any way depend on files superior or external to its assigned `<scope>/`. All declared paths and glob patterns in `trigger-policy-chain:`, `exists:`, and `references:` MUST be evaluated strictly relative to `<scope>/`. Any pattern attempting directory traversal outside `<scope>/` (e.g. using `../`) or using a leading `/` MUST be rejected during validation as a schema error. If, to be functional, a canon requires accessing or inspecting files superior to its scope, that canon file MUST be hoisted to the relevant parent directory's `.canons/` directory (or the repository root), and narrowed via path prefixes in its `trigger-policy-chain`, `exists`, and `references` as needed.

---

## 4. Metadata Schema & Derivation Rules

### 4.1 Schema Definitions
All YAML frontmatter fields are _optional_. Default / Resolution Order describes how those values are resolved during normalization.

| Field | Type | Default / Resolution Order | Description |
| :--- | :--- | :--- | :--- |
| **`id`** | `string` | 1. Frontmatter `id:`<br>2. File stem slug | Machine identifier used in Check Runs, CLI filtering, and state tracking. |
| **`title`** | `string` | 1. Frontmatter `title:`<br>2. First `# Heading` in body<br>3. `id` value converted to Title Case | Human-readable title displayed in check run summaries and reports. |
| **`trigger-policy-chain`** | `PolicyEntry[]` | 1. Frontmatter `trigger-policy-chain:`<br>2. `[{ allow: all }]` (all files) | Ordered, first-match-wins `allow`/`deny` path (and optional content) policy chain defining the file modifications that activate this canon for evaluation (implicit trailing `deny: all` when present). |
| **`exists`** | `string[]` | 1. Frontmatter `exists:`<br>2. `[]` (empty list) | Path globs of files that MUST exist in the target state (PR `HEAD`, local workspace, or speculative plan) for this canon to run; missing matches skip evaluation. |
| **`inspect`** | `string[]` | 1. Frontmatter `inspect:`<br>2. `["file_text", "pr_title?", "pr_body?"]` | Context elements prepared at intake and supplied during evaluation (supports `?` optional rider). |
| **`tags`** | `string[]` | 1. Frontmatter `tags:`<br>2. `[]` (empty list) | Categorical labels used for topical organization, cataloging, and selective filtering. |
| **`references`** | `string[]` | 1. Frontmatter `references:`<br>2. `[]` (empty list) | Path globs of persistent repository files read from disk and injected as grounding context. |

### 4.2 Deterministic Derivation Rules

When optional metadata fields are omitted, implementations MUST resolve them according to the following hierarchy:

1. **`id` Derivation:**
   * **Explicit ID:** If `id` is specified in frontmatter, implementations MUST normalize it into a canonical slug format:
     * Convert characters to lowercase.
     * Replace whitespace, slashes (`/`), and underscore characters (`_`) with hyphens (`-`).
     * Strip invalid characters (retaining only lowercase ASCII alphanumeric characters `[a-z0-9]` and hyphens `-`).
     * Collapse consecutive hyphens into a single hyphen, and trim leading and trailing hyphens.
   * **Implicit ID (Fallback):** If `id` is omitted, derive it from the canon's file name (excluding directory paths) by stripping the `.canon.md` extension and applying the normalization pipeline above.
   * **Validation:** A derived or explicit `id` MUST NOT be empty.
   * **Diagnostic Path:** Implementations SHOULD report the path relative to the nearest enclosing `.canons/` directory or pack root (e.g. `agent-orientation/agents-md-must-be-unconditional`, `auth/tokens-must-expire`) in diagnostic outputs, logs, and triage summaries to guide human and AI agent triage.
   * *Example (Local Implicit):* `.canons/prs-must-include-tests.canon.md` -> `prs-must-include-tests`
   * *Example (Nested Local Implicit):* `.canons/auth/tokens-must-expire.canon.md` -> `tokens-must-expire` (diagnostic path: `auth/tokens-must-expire`)
   * *Example (Standard Implicit):* `standard:canon-authoring/multi-obligation-canon-invariants-are-forbidden` -> `multi-obligation-canon-invariants-are-forbidden` (diagnostic path: `canon-authoring/multi-obligation-canon-invariants-are-forbidden`)
   * *Example (Extended Implicit):* `extended:readme-authoring/readme-must-lead-with-what-and-why` -> `readme-must-lead-with-what-and-why` (diagnostic path: `readme-authoring/readme-must-lead-with-what-and-why`)
   * *Example (Inline Implicit):* `inline:security/no-eval` -> `no-eval` (diagnostic path: `security/no-eval`)
   * *Example (Pack Implicit):* `security:auth/tokens-must-expire` -> `tokens-must-expire` (diagnostic path: `auth/tokens-must-expire`)
   * *Example (Explicit):* `id: "Auth: Token Expiry (v2)"` -> `auth-token-expiry-v2`

2. **`title` Derivation:**
   * If `title` is specified in frontmatter, use verbatim.
   * Otherwise, extract the first Markdown heading (`# Heading` or `## Heading`) found in the body.
   * If no heading exists, convert the derived `id` into Title Case (e.g. `prs-must-include-tests` $\rightarrow$ `"Prs Must Include Tests"`).

3. **`trigger-policy-chain` Derivation (Deterministic Path, File-Type & Content Filtering):**
   * Reuses the shared ordered path policy chain syntax from [Section 7](#7-workspace-policy-chains-canonspolicy-chainsyaml) (`- allow: <glob|all>` or `- deny: <glob|all>`), with optional `file-type:` qualifiers and optional content-matching riders (`match-str:` or `match-regex:`):
     ```yaml
     trigger-policy-chain:
       - deny: "**/test/**"
       - deny: "**/*.{test,spec}.{cj,mj,j,t}s"
       - deny: all
         file-type: typescript
         match-str: ["@generated", "DO NOT EDIT"]
       - allow: all
         file-type: go
         match-str: "//"
       - allow: all
         file-type: programming
         match-str: ["///", "//!", "/**", "\"\"\"", "'''"]
     ```
   * **Entry Syntax:** Ordered YAML sequence of mappings, each declaring exactly one action key (`allow` or `deny`) whose value is a non-empty path glob string or the sentinel `all` (matching every file in scope), optional leaf modifiers (`file-type:`, `match-shebang:`, `content-class:`, `semantic-class:`), and at most one optional content rider (`match-str:` or `match-regex:`). Globs MUST support recursive globstar (`**`) and brace expansion (`{alt1,alt2}`) for alternation (e.g., `src/**/*.{spec,test}.{js,ts}`).
   * **File-Type Qualifier (`file-type:`, OPTIONAL):**
     * Accepts a single non-empty canonical slug or a non-empty list of canonical slugs (evaluated disjunctively / logical OR, AND'd with the entry's path selector and optional riders).
     * Built-in `file-type` qualifiers are defined declaratively as an immutable catalog of named first-match-wins policy chains (`file-types:` mapping each lowercase slug to a non-empty `PolicyEntry[]` chain, plus optional `aliases:` for cold-boot validator hints). Canonical built-in slugs form a SemVer-governed public vocabulary: new slugs may be added in minor releases, while renaming or removing existing slugs is a breaking change. Repositories and monorepo scopes MAY extend this vocabulary with non-shadowing local qualifiers via `<scope>/.canons/file-types.yaml` ([Section 7.5](#75-scoped-file-type-catalogs-canonsfile-typesyaml)).
     * **Vocabulary Taxonomy:** Grounded in **GitHub Linguist** coarse format classes (e.g., `programming`, `markup`, `data`, `prose`), **`pre-commit`/`identify`** composable language and format slugs (e.g., `rust`, `python`, `yaml`, `markdown`, `image`), language traits (e.g., `static-typed`, `shell`), and orthogonal **role traits** anchored to deterministic platform-, tool-, or test-runner-mandated paths, filenames, and optional lazy content markers (e.g., `canon`, `ci-config`, `test-code`). Byte-level text/binary classification is owned exclusively by `content-class: text` / `content-class: binary` rather than `file-type:` tags.
     * **Deterministic Resolution & Chain-Inferred Subsumption:**
       1. **Declarative Policy Chains:** Each `file-type` evaluates its ordered `allow`/`deny` chain top-to-bottom (first-match-wins, implicit trailing `deny: all`) using the same path-glob, `file-type:`, `match-shebang:`, `content-class:`, and content-rider (`match-str:`/`match-regex:`) primitives as `trigger-policy-chain:`. Extension globs match case-insensitively (e.g., `.RS`, `.YAML`) while extensionless/dotfile filenames (e.g., `Makefile`, `Dockerfile`, `Jenkinsfile`, `LICENSE`) match case-sensitively.
       2. **Lazy Raw-Head & Content Resolution:** Chains declaring `match-shebang:` or `content-class:` lazily inspect the cached 8 KiB raw head (`#!` at byte 0 or `text`/`binary` byte sniff); chains declaring `match-str:` or `match-regex:` (such as inline test markers in `test-code`) lazily scan full scannable post-patch UTF-8 content (subject to the 1 MiB ceiling) only when earlier static and raw-head rules are indeterminate. Deleted, missing, oversized, or binary/non-UTF-8 files fail closed for shebang- or UTF-8 content-derived matches.
       3. **Acyclic DAG & Chain-Inferred Subsumption:** The `file-type:` reference graph MUST be acyclic. Static subsumption (`ancestor` subsumes `descendant`) is inferred directly from unconditional `allow: all` + `file-type:` entries appearing before any `deny` in `ancestor`'s chain (and their transitive closure), eliminating any separate `parents:` hierarchy.
   * **Shebang Matcher (`match-shebang:`, OPTIONAL):**
     * Accepts a single non-empty interpreter name string, a non-empty list of non-empty interpreter names (evaluated disjunctively / logical OR, AND'd with the entry's other selectors and modifiers), or the wildcard sentinel `"*"` (matching any valid UTF-8 line-1 `#!` shebang with a non-empty interpreter).
     * Evaluates against any file matching the path selector (not restricted to extensionless files) by lazily inspecting line 1 of the raw 8 KiB head for a `#!` prefix at byte 0.
     * Extracts the interpreter basename (stripping directory paths, unwrapping `env`, and skipping leading `-` flags and `KEY=VALUE` assignments) and matches either verbatim or after stripping trailing ASCII version digits and dots (e.g., `#!/usr/bin/env python3.12` matches `"python"`).
     * Fails closed (non-matching) on binary or non-UTF-8 heads, files without `#!` at byte 0, and deleted or unreconstructable files.
   * **Content Class Modifier (`content-class:`, OPTIONAL):**
     * Accepts the enum string `"text"` or `"binary"` (AND'd with the entry's other selectors and modifiers).
     * Evaluates via the lazy 8 KiB raw-head byte sniffer (`identify` / Git heuristic): any NUL byte (`0x00`) or invalid UTF-8 sequence within the first 8 KiB classifies as `binary`; valid UTF-8 without NUL bytes (including empty files) classifies as `text`.
     * Fails closed (non-matching for both `text` and `binary`) on deleted or unreconstructable files.
   * **Content-Matching Riders (`match-str:` / `match-regex:`, OPTIONAL, Mutually Exclusive):**
     * **`match-str:`** accepts a single non-empty literal substring or a non-empty list of non-empty literal substrings (evaluated disjunctively / logical OR, strictly case-sensitive).
     * **`match-regex:`** accepts a single non-empty regular expression or a non-empty list of non-empty regular expressions (evaluated disjunctively / logical OR) compiled with linear-time, ReDoS-safe regular expression semantics (Rust `regex` syntax: case-sensitive by default, `^`/`$` anchored to start/end of the full file so `^#!/` matches line 1 only, and `.` not matching `\n`). Standard inline flags (`(?i)`, `(?m)`, `(?s)`) are supported inside pattern strings (e.g., `"(?m)^//.*GENERATED"` or `"(?i)do not edit"`).
     * **Short-Circuit Evaluation:** Entries evaluate strictly in cost order: path glob → `file-type:` (zero-I/O static path/glob pass first, lazy 8 KiB raw-head or full UTF-8 content fallback only when needed) → `match-shebang:` (lazy 8 KiB line-1 `#!` peek) → `content-class:` (lazy 8 KiB `text`/`binary` byte sniff) → full content scan (`match-str:`/`match-regex:`) → lazy semantic exhibit classification (`semantic-class:`, deferred until after deterministic discovery). A qualified entry matches if and only if its path selector and every declared modifier (`file-type:`, `match-shebang:`, `content-class:`, content rider, and `semantic-class:`) all match.
     * **Target Content Resolution:** Content riders and raw-head modifiers (`file-type:` peeks, `match-shebang:`, `content-class:`) evaluate against post-patch file bytes/content (reconstructed in memory via the best-effort diff overlay under `--workspace-state base`). Non-scannable files (`Deleted` files, binary or non-UTF-8 files for UTF-8 content riders, `match-shebang:`, and `semantic-class:`, missing files on workspace-absent diff replays, and files exceeding a 1 MiB scan ceiling for content riders) MUST be treated as non-matching rather than failing discovery.
   * **Semantic Class Modifier (`semantic-class:`, OPTIONAL):**
     * Accepts a single non-empty canonical `<axis>:<slug>` string or a non-empty list of canonical slugs (evaluated disjunctively / logical OR, AND'd with the entry's path selector and other deterministic modifiers).
     * **Built-In & Scoped Declarative Vocabulary:** Canonical semantic classes are defined declaratively as an immutable built-in catalog mapping each namespaced `<axis>:<slug>` to a concise, high-salience description (from which evaluators synthesize the discriminative yes/no classification question), plus optional validator aliases. Semantic classes form a SemVer-governed multi-label, non-mutually-exclusive vocabulary covering orthogonal functional document axes not reliably identifiable from filenames or extensions (such as `audience:*`, `diataxis:*`, and `doc:*`); the exact set of built-in slugs is governed by the evaluator's declarative semantic-class catalog rather than enumerated normatively in this specification. Repositories and monorepo scopes MAY extend this vocabulary with non-shadowing local classes and aliases via `<scope>/.canons/semantic-classes.yaml` ([Section 7.6](#76-scoped-semantic-class-catalogs-canonssemantic-classesyaml)).
     * **Offline Determinism & Deferred Resolution:** Static discovery MUST remain offline and deterministic. When evaluation reaches an entry declaring `semantic-class:` after all deterministic modifiers on that entry pass, evaluators MUST resolve the chain deterministically if all reachable post-entry outcomes share the same polarity (`allow` or `deny`), and otherwise provisionally admit the `(canon, exhibit)` pair for deferred semantic classification against post-patch whole-file content.
     * **Prohibited in `file-types.yaml`:** `semantic-class:` MUST NOT be declared inside `file-types.yaml` catalogs so `file-type:` remains strictly deterministic and offline.
   * **Evaluation Order:** Strictly top-to-bottom, **first-match-wins**. When `trigger-policy-chain` is present, unmatched files fall through to an **implicit trailing `deny: all`**.
   * **Default When Omitted:** When `trigger-policy-chain` is omitted, defaults to `[{ allow: all }]` (matching all repository files in scope), preserving Zero Barrier to Entry ([Section 1.3.1](#13-core-principles)).
   * **Scoped Canons & Scope Containment:** For scoped canons located in `<scope>/.canons/`, every entry's path glob MUST be evaluated strictly relative to `<scope>/`. Leading `/` absolute paths and `../` directory traversal segments MUST be rejected during validation as schema errors.
   * **Validation:**
     * Explicit empty `trigger-policy-chain: []` or explicit `null` MUST fail `validate`.
     * Path selectors (`allow:` / `deny:` values) in `trigger-policy-chain:`, `file-types.yaml`, and `survey-context-chain:` MUST NOT embed modifier key prefixes (`file-type:`, `semantic-class:`, `content-class:`, `match-str:`, `match-regex:`, `match-shebang:`, or the common shorthand `match-re:`, matched case-insensitively). Conforming validators MUST reject such patterns as schema errors with context-aware remediation hints showing the canonical sibling-modifier form (for example, `allow: all` with sibling `file-type: rust` in `trigger-policy-chain:`, noting `semantic-class:` is forbidden in `file-types.yaml`, and noting that `survey-context-chain:` accepts path globs or `all` only).
     * Unknown `file-type:` slugs or empty/null `file-type:` values MUST fail `validate` with actionable suggestions (curated `aliases:` hints from the built-in and visible ancestor/local `file-types.yaml` catalogs such as `ts` → `typescript`, `py` → `python`, `c++` → `cpp`, `ci` → `ci-config`, `tests` → `test-code`, plus edit-distance suggestions). Authoring `file-type: text` or `file-type: binary` MUST fail `validate` with a targeted remediation hint directing the author to `content-class: text` or `content-class: binary`.
     * Malformed `match-shebang:` values (non-string, empty/whitespace-only string, empty list, or list containing non-string or empty/whitespace-only entries) or invalid `content-class:` values (anything other than `"text"` or `"binary"`) MUST fail `validate` with actionable remediation hints.
     * Unknown, empty, or malformed `semantic-class:` values MUST fail `validate` with actionable suggestions (curated `aliases:` hints from the built-in and visible ancestor/local `semantic-classes.yaml` catalogs plus edit-distance suggestions, and a scope-visibility note when the slug exists only in a non-visible workspace scope). Combining `content-class: binary` with `semantic-class:` on the same entry MUST fail `validate` as statically unsatisfiable.
     * Combining both `match-str:` and `match-regex:` on the same entry, specifying empty/null riders or empty pattern strings, or supplying syntactically invalid regular expressions MUST fail `validate`.
     * An untriggerable chain with no reachable `allow:` entry (e.g., deny-only chains, or `allow:` entries appearing after an unqualified `- deny: all` / `- deny: "**/*"`) MUST fail `validate`. A qualified catch-all entry (e.g., `- deny: all` or `- allow: all` with `file-type:`, `match-shebang:`, `content-class:`, `match-regex:`, `match-str:`, or `semantic-class:`) is conditional and does NOT render subsequent unrelated entries unreachable.
     * Entries occluded by earlier unconditional or set-covering entries across path, `file-type:`, `match-shebang:`, and `content-class:` (including pure extension globs such as `**/*.rs` occluded by `allow: all` + `file-type: programming`, and cross-axis implications such as `content-class: text` subsuming `match-shebang:` and UTF-8 content riders) SHOULD be flagged as unreachable warnings (`no-subsumed-globs`).

4. **`inspect` Derivation:**
   * If omitted, defaults to `["file_text", "pr_title?", "pr_body?"]`.
   * **Separation of Concerns:** `trigger-policy-chain:` governs file-level filtering (path globs, `file-type:`, `content-class: text | binary`, `match-shebang:`, content riders, and `semantic-class:`), whereas `inspect:` declares which **exhibit planes** must be available in the filing for the canon to apply.
   * Supported tokens include:
     * `file_text`: UTF-8 text (RFC 3629) of matched target files, satisfied on both delta filings (unified diff hunks with optional head context) and static snapshot filings (materialized workspace files or bounded repository snapshots).
     * `diff`: Unified diff hunks (POSIX `diff -u` / GNU diffutils format) of changed files, satisfied strictly when matched files are present as delta diff entries; unsatisfied on static snapshot filings so change-only canons are pruned without consuming model tokens.
     * `pr_title`: Pull request title text.
     * `pr_body`: Pull request description / body markdown.
     * `commit_messages`: Commit messages associated with the pull request.
     * `linked_issues`: Titles, bodies, and metadata of issues linked to or referenced by the pull request.
   * **File-Exhibit Plane Resolution & Mixed Filings:**
     * `file_text` is satisfied whenever at least one target file matches `trigger-policy-chain:`, regardless of whether the filing supplies unified diffs or static file snapshots. On delta filings, `file_text` canons evaluate against unified diff hunks (with head context) rather than forcing full-file dumps; on static snapshot filings, they evaluate against UTF-8 file snapshots.
     * `diff` is satisfied strictly when at least one matched file is supplied as a unified diff entry. When a filing combines diff entries and non-diff target paths, a canon inspecting `diff` without `file_text` retains only matched files present as diff entries, whereas a canon inspecting `file_text` retains all matched files.
   * **Required vs. Optional Modifiers (`?` Rider):**
     * **Required Plane (Default, e.g. `file_text`, `diff`, `pr_body`):** The filing MUST contain this exhibit plane for the canon to apply. A canon is pruned during discovery unless all of its declared required exhibit planes are satisfied in the intake filing.
     * **Optional Plane (`?` Suffix, e.g. `pr_title?`, `pr_body?`):** An aspirational exhibit plane. If present in the intake filing, it is retained and admitted as evidence. If absent, the canon is NOT pruned and evaluates without that exhibit.
     * **All-Optional Edge Case:** If all declared `inspect` tokens bear the `?` modifier (e.g. `[file_text?, pr_body?]`), the canon requires at least one of the declared planes to be present in the intake filing.
   * **Runtime Resolution Semantics for `pr_title` and `pr_body`:**
     * In GitHub Actions and CI webhook environments, `pr_title` and `pr_body` evaluate to the active pull request title and body respectively.
     * In local CLI environments (e.g. evaluating uncommitted changes or a local branch prior to opening a PR), `pr_title` and `pr_body` MAY be supplied by explicit command line flag or other input mechanism.
   * **Discovery & Boundary Semantics for `linked_issues`:**
     * **Discovery:** Implementations SHOULD discover linked issues via:
       1. Explicit pull request closing references via GitHub's API (`closingIssuesReferences`).
       2. Standard closing keywords in the pull request body matching the case-insensitive pattern `(close[sd]?|fix(e[sd])?|resolve[sd]?)\s+#(\d+)`.
     * **Payload Boundary:** For each discovered issue, the injected payload MUST include the issue number, title, author, labels, and issue body Markdown.
     * **Token Preservation Boundary:** To preserve context window hygiene, issue comments and reaction trails MUST be excluded by default.
     * **Direct Specification:** In local CLI environments, `linked_issues` MAY be supplied by external file content via explicit command line flag or other input mechanism.
   * **Discovery & Boundary Semantics for `commit_messages`:**
     * **Discovery:** In pull request CI contexts, implementations SHOULD fetch commits associated with the pull request via the forge's pull request commits endpoint (e.g., `GET /repos/{owner}/{repo}/pulls/{pull_number}/commits`), following pagination in chronological order up to a bounded ceiling (250 commits, matching GitHub's PR commits limit) and emitting a diagnostic warning if truncated at the cap.
     * **Payload & Token Preservation Boundary:** For each commit, the injected payload MUST carry the normalized commit message and optional commit SHA (`sha`) when available. To preserve context window hygiene, commit diffs/stats, tree/parent hashes, signatures/verification metadata, timestamps, and author/committer emails MUST be excluded by default.
     * **Normalization, Ordering & Deduplication:** Implementations MUST normalize `\r\n` line endings to `\n`, trim leading/trailing whitespace on commit messages (preserving internal blank lines in multi-line bodies), normalize blank SHAs to absent, and drop blank/whitespace-only entries (collapsing an empty resulting list to absent). Implementations MUST preserve chronological/ingestion order (never sort lexicographically) and MUST deduplicate only on identical non-empty SHA values—never deduplicating by message text, since distinct commits sharing identical subjects remain distinct exhibits.
     * **Direct Specification:** In local CLI environments, `commit_messages` MAY be supplied via repeatable literal flags or structured JSON file/stdin operands.

5. **`tags` Derivation:**
   * If omitted, defaults to an empty list: `[]`.
   * **Scalar Coercion:** If specified in frontmatter as a single scalar string (e.g. `tags: canon-authoring`), implementations MUST coerce it to a single-element list (`["canon-authoring"]`).
   * **Normalization (Slugification):** Each tag MUST be normalized into a canonical slug format:
     * Convert characters to lowercase.
     * Replace whitespace and underscore characters (`_`) with hyphens (`-`).
     * Strip invalid characters (retaining only lowercase ASCII alphanumeric characters `[a-z0-9]` and hyphens `-`).
     * Collapse consecutive hyphens into a single hyphen, and trim leading and trailing hyphens.
     * Empty or whitespace-only tags MUST be discarded.
     * *Example:* `tags: [Architecture, "API Design", core_module]` -> `["architecture", "api-design", "core-module"]`.
   * **Deduplication:** Implementations MUST deduplicate tags while preserving declaration order.

6. **`exists` Derivation (State Preconditions):**
   * If omitted, defaults to an empty list: `[]`.
   * **Scalar Coercion:** A single string MUST be coerced to a single-element list.
   * **Resolution Target:** Evaluated against the **Target File Tree** representing the final state being tested:
     * **CI / Pull Request Context:** The repository tree at the commit being evaluated (`HEAD`).
     * **Local Working Tree Context:** The active filesystem working directory (including uncommitted and untracked changes).
     * **Speculative / Plan Context:** Implementations supporting dry-run or planning modes MAY project hypothetical or staged file paths into the target file tree prior to matching.
   * **Condition:** All patterns in `exists` MUST match at least one file present in the Target File Tree. If any pattern matches zero files:
     * Implementations MUST skip evaluation of the canon.
     * Implementations SHOULD emit a diagnostic notice indicating the unmet precondition.
   * **Scoped Canons & Scope Containment:** In accordance with [Section 3.3](#33-scoped-canons-monorepo-packages), preconditions for scoped canons MUST be evaluated strictly against the Target File Tree within `<scope>/`. Patterns MUST NOT attempt directory traversal outside `<scope>/`.

7. **`references` Derivation (Auditor Context Injection):**
   * If omitted, defaults to an empty list: `[]`.
   * **Scalar Coercion:** A single string MUST be coerced to a single-element list.
   * **Semantics:** Specifies file paths or globs whose text contents MUST be loaded and passed to the Deep Auditor within `<reference_documents>`.
   * **Scoped Canons & Scope Containment:** In accordance with [Section 3.3](#33-scoped-canons-monorepo-packages), reference paths and globs for scoped canons MUST resolve strictly within `<scope>/`. Scoped canons MUST NOT reference files superior or external to `<scope>/`.
   * **Missing Files:** Patterns that match 0 files are non-fatal; evaluation proceeds and a diagnostic notice is emitted.
   * **Caps:** Subject to file count (default: 5) and byte size (default: 32KB) limits.

8. **`invariant` Derivation (The Invariant Statement):**
   * If a Markdown body contains text outside recognized directive blocks (`Exception`, `Precedent`, `Rationale`, `Remediation`), the first text block (excluding any opening `#` or `##` heading) MUST be used as the invariant statement.
   * If the Markdown body is empty, or consists solely of headings or directives with zero invariant body text (e.g., a 0-byte file such as `all-caps-spec-must-refer-to-spec-md.canon.md` or a heading-only file `# PRs Must Include Tests`), implementations MUST fall back to using the derived `title` as the invariant statement.
   * *Rationale:* Adhering to Principle 1.3.1 (Zero Barrier to Entry) and canon naming standards (`canon-names-must-state-invariants`), a canon's filename or heading embodies its normative policy. This guarantees that minimal, 0-byte, or heading-only files function as valid, evaluable canons without producing empty evaluation prompts.

### 4.3 Frontmatter Extension Fields (`x-*`)

To support non-normative, tool- or organization-specific metadata (such as preset curation tags `x-presets`, ownership `x-owner`, or compliance mappings `x-compliance`) without colliding with future specification fields:

* **Reserved Prefix:** Frontmatter keys prefixed with `x-` followed by a non-empty suffix (e.g., `x-presets`, `x-owner`) are reserved as an opaque extension namespace. Future versions of `SPEC.md` MUST NOT standardize a normative frontmatter key beginning with `x-`.
* **Validator Acceptance:** Conforming validators MUST accept `x-*` keys (with a non-empty suffix) without emitting unrecognized-key warnings or errors, while continuing to enforce valid YAML syntax and duplicate-key diagnostics (including duplicate `x-*` keys). Bare `x-` (empty suffix) is NOT a valid extension key and MUST remain subject to unrecognized-key diagnostics.
* **Canonicalization & Prompt Isolation:** Conforming canonicalizers and evaluators MUST omit or ignore `x-*` keys during canonicalization and MUST NOT inject `x-*` keys or values into heuristic or model evaluation prompts.

---

## 5. Directives & Reserved Keywords

Canons compose a progressive **Canon Anatomy** across five complementary roles:
* **What (The Invariant):** The normative boundary condition specifying what MUST or MUST NOT be true (formulated with RFC 2119 keywords).
* **When (Permissible Deviations):** The `Exception` directive defining strict conditions under which an invariant violation is waived.
* **Which (Authoritative Citations):** The `Precedent` directive naming the external standards, specifications, or canonical literature that anchor the rule.
* **Why (The Rationale):** The `Rationale` directive articulating *why* the invariant exists (Chesterton's Fence) when the trade-off or failure mode is non-obvious.
* **How (Remediation):** The `Remediation` directive instructing the contributor on actionable steps required to achieve compliance upon failure when non-obvious.

Canon text may include reserved semantic directives to govern auditor behavior, anchor authoritative precedent, convey author intent, and direct contributor remediation:

| Directive | Anatomy Role | Target Actor | CI Role / Verdict | Normative Contract |
| :--- | :--- | :--- | :--- | :--- |
| **None** (Default) | **What** | Contributor | **`fail`** (Blocking) | PR violates the invariant. Auditor reports the violation and failure rationale with no further advice. |
| **`Exception`** | **When** (Permissible Deviations) | Evaluator (Clerk AI) | Conditional **`pass`** | Defines strict conditions under which an invariant violation is waived. If conditions are met semantically, verdict transitions from `fail` $\rightarrow$ `pass`. |
| **`Precedent`** | **Which** (Authoritative Citations) | Evaluator (Clerk AI) & Explainer (AI Assistant) | Informative (Non-normative standard anchor) | **Authoritative Citation.** Names external standards, specifications, or canonical literature anchoring the invariant. Evaluator AI uses it for edge-case exegesis without importing unstated requirements beyond the written invariant; omitted from forward-pass relevance screening (`docket`/`admit`/`apprise`) to avoid lexical or language priming. |
| **`Rationale`** | **Why** | Evaluator (Clerk AI) & Explainer (AI Assistant) | Informative (Explanatory context) | **Chesterton's Fence.** Explains *why* the canon exists if not self-evident. Evaluator AI uses it to disambiguate edge cases against author intent; auditor quotes or synthesizes it in check runs and reports to explain why the invariant is in place. |
| **`Remediation`** | **How** | Contributor | **`fail`** (Blocking) | **Contributor action required.** Auditor instructs the contributor on actions needed to unblock the PR (e.g., pointing to required templates or documentation). |

> **Exception Normative Constraints & Auditor Behavioral Contracts:**
> Real-world engineering invariants frequently admit legitimate escape hatches (e.g. performance hot-paths, transitional shims, or vendor workarounds). To ensure escape hatches preserve architectural integrity:
> * **Short-Circuit to Pass:** When an invariant violation is detected, the evaluator AI screens the diff and pull request context against declared `Exception` clauses. If all criteria of an exception are met semantically, the check short-circuits and resolves to `pass`, recording the matched exception clause and justification in the Check Run summary.
> * **Semantic Sufficiency Over Syntactic Presence:** Unlike deterministic linters that only verify comment flags (such as `// eslint-disable-next-line` or `// canon-ignore`), the Auditor MUST evaluate the *substantive content*, factual grounding, and truthfulness of the justification against the diff and PR context. A hand-wavy or tautological comment (e.g., `// bespoke: this is faster`) MUST fail an exception demanding specific, measurable performance benchmarks or CVE isolation.
> * **Plurality & Closed-World Evaluation (Logical OR):** The declared `Exception` clauses constitute the exhaustive set of permissible waivers and evaluate independently as a closed-world logical OR ($P \leftrightarrow (Q_1 \lor Q_2 \lor \dots)$). If any single exception clause is fully satisfied, the invariant violation is waived; if none is satisfied, the violation stands.
> * **Conditional & Biconditional Formulation (ADVISORY):** Authors SHOULD formulate `Exception` clauses using RFC 2119 `MAY` paired with an explicit, verifiable condition:
>   * When a canon declares a **single** `Exception` clause, authors SHOULD use biconditional `MAY ... IFF ...` ("if and only if", e.g. `MAY be introduced IFF accompanied by...`) to emphasize the strict boundary.
>   * When a canon declares **two or more** `Exception` clauses, authors SHOULD use conditional `MAY ... IF ...` on each clause rather than repeating `IFF`. Separate biconditionals ($P \leftrightarrow Q$ and $P \leftrightarrow R$) formally contradict each other whenever one exception holds and another does not; the closed-world boundary is carried by the `Exception` directive set as a whole.
> * **Orthogonality & Antecedent Gating:** `Exception` is orthogonal to `Precedent`, `Rationale`, and `Remediation`. It acts as an antecedent gate before contributor remediation: if an exception is met, the check passes without triggering `Remediation`. If all exception clauses fail, the violation stands, executing `Remediation` (`fail`) or default blocking `fail`.

> **Precedent Normative Constraints & Advisory Guidance:**
> When a canon invariant codifies an established domain practice, formal specification, or industry consensus, authors SHOULD cite the governing standard or canonical literature in a dedicated `Precedent:` directive rather than folding citations into the invariant opening or a needless `Rationale:`:
> * **Single Occurrence:** A canon SHOULD declare at most one `Precedent` directive, listing one or more authoritative references concisely (e.g., `Precedent: RFC 2119; POSIX.1-2017; clig.dev`).
> * **Non-Normative Exegesis Only:** `Precedent` is strictly non-normative. Evaluators MUST NOT fail code for violating external requirements of a cited standard that are not stated in the canon's own Normative Invariant (`What`).
> * **AI Evaluator Latent Anchoring & Screening Isolation:** Explicit standard citations act as high-affinity latent anchors for frontier reasoning models during substantive adjudication (`audit`), activating pre-trained clusters of architectural intent, edge-case nuances, and industry consensus without verbose prompt overhead. Separating `Precedent:` from the invariant keeps the invariant's grammatical subject focused on the governed construct and keeps forward-pass relevance screeners (`docket`, `admit`, `apprise`) free of citation or language priming.

> **Rationale Normative Constraints & Advisory Guidance:**
> To preserve clarity and prevent prompt dilution:
> * **Conciseness Limit:** A `Rationale` SHOULD be a single sentence (or <= 30 words). Lengthy essays MUST be deferred to external documentation files or pull request descriptions.
> * **Non-Duplication:** A `Rationale` MUST NOT merely restate the negative invariant rule (e.g., "Files must not be empty because empty files are disallowed"). It MUST articulate the underlying engineering rationale, architectural trade-off, or failure mode being prevented (Chesterton's Fence).
> * **Omission When Self-Evident:** Omit `Rationale:` when the engineering trade-off or failure mode is self-evident; use `Precedent:` alone when only an authoritative standard citation is needed.

### 5.1 Syntax Forms

Directives MAY be expressed via inline keywords or explicit Markdown section headers:

#### A. Inline Annotation Syntax

**Typographic Styling & Visual Affordances (Informative):** Directives in raw Markdown are recognized with or without bold asterisks (e.g. `Exception:`, `**Exception:**`, `Precedent:`, `**Precedent:**`, `Rationale:`, `**Rationale:**`, `Remediation:`, `**Remediation:**`).

Examples:
```markdown
Standard platform APIs MUST be used rather than introducing bespoke implementations.

Exception: A bespoke implementation MAY be introduced IF accompanied by an inline comment explaining a specific, measurable performance result.

Exception: A bespoke implementation MAY be introduced IF isolating a documented security vulnerability or CVE.
```
```markdown
Boolean-returning functions MUST document both `true` and `false` return polarity in their doc comments.

Precedent: Google Style Guides; Effective Java (Item 56).
```
```markdown
PRs introducing user-facing features must update documentation. **Remediation:** Suggest a specific section under `docs/` to be updated.
```
```markdown
PRs modifying UI components must include manual test scripts. **Remediation:** Document a 3-step manual test script in the PR description verifying user interaction.
```
```markdown
Each canon invariant MUST state a single obligation rather than conjoining independent obligations into one rule. Precedent: ISO/IEC/IEEE 29148 (Singular Requirements). Rationale: The Caseload already composes separate canon files as a logical `AND`; bundling independent obligations induces evaluation flakiness.
```
```markdown
Each canon file name MUST state a testable invariant rather than a passive topic. Rationale: Canon Clerk derives check run titles from file stems; invariant names ensure CI reports immediately communicate expectations.
```

#### B. Section Header Syntax
**Section Header Plurality:** Implementations MUST recognize both `## Exceptions` (plural) and `## Exception` (singular) for section header syntax.

```markdown
## Rule
Standard, built-in platform functions MUST be used rather than introducing bespoke implementations.

## Exceptions
- A bespoke implementation MAY be introduced IF accompanied by an inline comment explaining a specific, measurable performance result.
- A bespoke implementation MAY be introduced IF isolating a documented security vulnerability or CVE.

## Precedent
POSIX.1-2017; The Pragmatic Programmer (DRY).

## Rationale
Custom utility functions increase maintenance drag and duplicate vetted runtime capabilities.

## Remediation
Replace custom utilities with platform equivalents, or supply the required benchmark/CVE documentation.
```
```markdown
## Remediation
Direct the author to `docs/contributing.md#test-plans` and enumerate the missing verification criteria.
```
```markdown
## Rationale
Manual verification instructions ensure reviewers can reproduce visual flow and interactive state transitions that automated unit tests may miss.
```

### 5.2 Auditor Interpretation & Prompt Contract
Unlike static linters, canon evaluators do not employ a deterministic pre-parser or regex tokenizer to extract directive text blocks for substantive adjudication. Instead, the canon's structured fields and Markdown body are supplied according to each pipeline stage's role:

1. **Capitalized Proper Noun Signaling:** Authors SHOULD capitalize `Exception`, `Precedent`, `Rationale`, and `Remediation` (e.g., `Exception:`, `**Exception:**`, `## Exceptions`, `## Exception`, `Precedent:`, `**Precedent:**`, `## Precedent`, `**Remediation:**`, `## Remediation`, `Rationale:`, `**Rationale:**`, `## Rationale`) to clearly signal intentional directive semantics to the frontier model.
2. **Prompt-Level Behavioral Contract:** Deep Auditor system instructions MUST define the operational meaning of `Exception`, `Precedent`, `Rationale`, and `Remediation`, instructing the reasoning model to map them directly to its structured output payload and evaluation process:
   * **`Exception`** $\rightarrow$ Screen intake context against declared exception criteria; if semantically satisfied, short-circuit verdict to conditional `pass`, recording the matched exception clause and justification in the audit report.
   * **`Precedent`** $\rightarrow$ Anchor edge-case exegesis in the cited authoritative standard or canonical literature without expanding the normative scope beyond the written invariant; omitted from forward-pass relevance screening (`docket`, `admit`, `apprise`) so citations do not prime language or domain matching.
   * **`Remediation`** $\rightarrow$ Formulate actionable author instructions in the response `remediation` field, resulting in a blocking `fail` (or `action_required`).
   * **`Rationale`** $\rightarrow$ Ground evaluation in author intent, and formulate explanatory context in the response `rationale` field (or synthesized review feedback) explaining why the invariant exists.
3. **Exegesis & Edge-Case Disambiguation:** The evaluator AI and downstream AI assistants MUST use `Precedent` and `Rationale` as interpretive lenses during semantic exegesis:
   * **Edge-case disambiguation:** When diffs present borderline, ambiguous, or technically complex compliance scenarios, the evaluator AI disambiguates author intent against the stated `Precedent` and `Rationale` rather than applying naive or superficial literalism.
   * **Latent standard anchoring:** Citations to authoritative standards in `Precedent` (e.g. POSIX, RFCs, SemVer, clig.dev) ground the model in established industry definitions, eliminating hallucinations or arbitrary stylistic debates during compliance screening.
   * **Explanatory check runs:** In check run reports and review comments, the auditor quotes or synthesizes the `Rationale` (and relevant `Precedent`) to explain to the PR author *why* the invariant is in place, grounding any violation or advisory in architectural context.
4. **Resilience to Variation:** Because evaluation is performed contextually by the reasoning model rather than through rigid AST pattern-matching, minor natural language phrasing variations (e.g., `**Remediation for author:**`, `### Remediation`, `**Guidance:**`, `Precedent:`, `**Precedent:**`, `Rationale:`, `**Rationale:**`, or `### Why this rule exists`) remain fully functional.

---

## 6. File Naming & Collision Conventions

1. **Assertive Invariant Slugs (RECOMMENDED):**  
   Canons SHOULD be named using descriptive kebab-case slugs with the `.canon.md` extension that state the invariant being enforced (e.g., `prs-must-document-new-features.canon.md`, `services-must-maintain-bounded-contexts.canon.md`).
2. **Decision-Model Subject Precision (RECOMMENDED):**  
   Canons SHOULD maximize semantic precision for forward-pass decision models (`docket`, `admit`, `vet`) by naming the exact governed construct as the filename's subject rather than repeating a broader enclosing directory prefix when a narrower subject improves screening accuracy. Because forward-pass decision models evaluate canon paths, derived `id`s, and derived `title`s alongside body text without multi-step reasoning, directory structure (e.g., `.canons/cli/`) SHOULD provide topical grouping while the filename stem matches the specificity of the body invariant (e.g., `boolean-cli-flags-must-use-positive-polarity.canon.md` rather than `cli-flags-must-use-positive-polarity.canon.md` when the invariant governs boolean CLI flags). For prohibition rules, authors SHOULD invert container-first omission phrasing (`<container>-must-omit-<anti-pattern>.canon.md`) into front-loaded `<anti-pattern>-in-<container>-{is,are}-forbidden.canon.md` slugs (e.g., `change-history-in-code-comments-is-forbidden.canon.md` rather than `code-comments-must-omit-change-history.canon.md`) so the forbidden construct leads the subject slot.
3. **Collision Resistance & Disambiguation:**  
   Within Canon Clerk, canon identity and uniqueness are governed by their source-qualified reference (workspace-relative path for local canons, `standard:<path>` for standard rules, `extended:<path>` for opt-in shipped rules, or `<pack-alias>:<path>` for library canons):
   * Within a single directory or pack root, filesystem uniqueness structurally prevents identical paths.
   * Canons sharing identical filenames or derived `id`s across disparate sources (e.g. `standard:auth/tokens-must-expire` vs local `.canons/auth/tokens-must-expire.canon.md`) or disjoint monorepo scopes (e.g. `packages/auth/.canons/tokens-must-expire.canon.md` vs `packages/billing/.canons/tokens-must-expire.canon.md`) represent distinct statutory authorities and do NOT collide.
   * In user-facing reports, summaries, and CLI outputs where bare `id`s would be ambiguous within an active evaluation run, implementations SHOULD qualify the display name using the canon's diagnostic path or source-qualified reference (e.g. `auth/tokens-must-expire`, `standard:canon-authoring/multi-obligation-canon-invariants-are-forbidden`, `security:auth/tokens-must-expire`).

---

## 7. Workspace Policy Chains (`.canons/policy-chains.yaml`)

Workspace policy chain files provide a declarative, version-controlled mechanism for repositories and monorepo packages to govern both canon enforcement (`canon-policy-chain:`) and repository-identity survey context (`survey-context-chain:`) from `<scope>/` downward—without forking rule packs or authoring custom `.canon.md` files.

### 7.1 File Location, Scope Boundary & Trust Boundary

* **Canonical Path:** Policy chain files MUST reside at `<scope>/.canons/policy-chains.yaml` as a direct child of a `.canons/` directory. Alternate filenames (such as `.canons/config.yaml`, `config.yml`, `policy-chains.yml`, `.canon-clerk.yaml`, or root-level config files) MUST NOT be loaded.
* **Unified Jurisdiction:** `<scope>/.canons/policy-chains.yaml` governs `<scope>/**`, sharing the exact same scope boundary and subordination rules ([Section 3.2](#32-workspace-discovery--scoping)—no `../` traversal outside `<scope>/`) as `<scope>/.canons/**/*.canon.md`.
* **No Nesting Inside `.canons/`:** Policy files placed in topical subdirectories inside `.canons/` (e.g., `.canons/security/policy-chains.yaml`) MUST be ignored and SHOULD emit a non-fatal diagnostic warning.
* **Workspace Root Boundary:** Discovery MUST be bounded by the workspace / Git repository root and MUST NOT traverse above it.
* **Security Boundary (`--workspace-state base`):** When evaluating untrusted changes against a trusted base checkout (e.g., GitHub Actions `pull_request_target` with `--workspace-state base`), `.canons/policy-chains.yaml` MUST always be read from the trusted checkout on disk and MUST NOT be patched from in-flight diff streams, preventing untrusted PRs from injecting `- deny: all` to bypass CI.
* **Repo-Policy vs. Clerk-Runtime Isolation:** `.canons/policy-chains.yaml` strictly governs declarative workspace policy chains (`canon-policy-chain:` and `survey-context-chain:`). Clerk runtime knobs—provider credentials, endpoint URLs, model bindings, and execution/character/token budgets (`max_file_chars`, `max_total_chars`, etc.)—MUST remain outside the workspace (`~/.config/canon-clerk/config.json`, environment variables, and CLI flags) and MUST be rejected if present in `.canons/policy-chains.yaml`.

### 7.2 Schema & Validation Contract

A `.canons/policy-chains.yaml` file MUST be a valid UTF-8 YAML mapping. An empty file or empty chain lists (`canon-policy-chain: []`, `survey-context-chain: []`) are valid no-ops that fall through to their enclosing scopes and built-in defaults.

```yaml
# <scope>/.canons/policy-chains.yaml
# Evaluated top-to-bottom; first match wins.
canon-policy-chain:
  # Deny all standard canons on third-party and generated files
  - deny: "standard:**"
    exhibits: ["third_party/**", "**/*.generated.ts"]

  # Exempt legacy code from standard API design canons
  - deny: "standard:api-design/**"
    exhibits: "src/legacy/**"

  # In a child scope (e.g. packages/ui/.canons/policy-chains.yaml), disable an
  # inherited repo/ancestor canon without breaking subordination (no ../)
  - deny: "parents:architecture/foo"

  # Explicitly opt in to an extended shipped pack repo-wide (omit exhibits: so
  # each canon's own trigger-policy-chain governs which files it evaluates)
  - allow: "extended:readme-authoring/**"

  # Explicitly opt in to all canon-authoring standard canons
  - allow: "standard:canon-authoring/*"

  # Catch-all: allow default-on realms (local + standard:) while letting
  # unmatched extended: packs fall through to implicit deny
  - allow: default

  # Or use `deny: all` as a universal kill switch / subtree isolator (halting
  # fall-through for local, standard:, and extended: alike):
  # - deny: all

survey-context-chain:
  # Exclude generated or noisy manifests from repository-identity survey
  - deny: "docs/generated/**"

  # Include architecture overview docs alongside built-in root defaults
  - allow: "docs/architecture.md"
  - allow: "README.md"
```

* **`canon-policy-chain:`** Ordered list of policy chain entries evaluated top-to-bottom (first match wins). Each entry MUST be a mapping specifying:
  * **Action & Canon Selector (REQUIRED):** Exactly one action key—`allow` or `deny`—whose value is a non-empty `<canon-selector>` string:
    * `default` — matches default-on realms (`local`, `parents:`, and `standard:`, leaving room for explicitly mounted future `packs:` to be default-on), while letting `extended:` canons continue falling through to enclosing scopes and their implicit `deny`. Both `allow: default` (safe catch-all or greenfield child-scope reset) and `deny: default` (opt out of baseline while keeping explicit `extended:` packs) are valid.
    * `all` — matches every canon in scope across all realms (`local`, `parents:`, `standard:`, and `extended:`). `deny: all` is the universal kill switch and monorepo subtree isolator. **`allow: all` MUST be rejected fail-fast (exit code `2`)** in `canon-policy-chain:` because `extended:` contains opt-in and potentially mutually incompatible rule packs; implementations MUST emit actionable remediation recommending `allow: default` plus explicit `allow: "extended:<pack>/**"` selectors (`allow: all` remains valid in path-based `trigger-policy-chain:` and `survey-context-chain:`).
    * `standard:<path-or-glob>` — matches embedded standard canons (e.g., `standard:**`, `standard:api-design/**`, `standard:canon-authoring/*`).
    * `extended:<path-or-glob>` — matches embedded opt-in extended canons (e.g., `extended:readme-authoring/**`, `extended:conventional-commits/*`). `allow: "extended:**"` is syntactically valid as an explicit, deliberate opt-in to all shipped extended packs, though pack-scoped selectors (`extended:<domain>/**`) are RECOMMENDED.
    * `parents:<path-or-glob>` — pseudo-realm matching local canons residing in any strictly enclosing ancestor `<ancestor>/.canons/` scope by their `.canons/`-relative diagnostic path ([Section 4.2](#42-deterministic-derivation-rules)), allowing child scopes to selectively override inherited canons without `../` traversal or hardcoded repo-root paths. In root `.canons/policy-chains.yaml`, `parents:` selectors match zero canons.
    * `<path-or-glob>` — matches local canons residing inside `<scope>/.canons/` (evaluated relative to `<scope>/.canons/`).
    * **Extension Normalization:** The canonical selector form is extensionless (matching [Section 4.2](#42-deterministic-derivation-rules) diagnostic paths and `standard:`/`extended:`/`<pack>:` references). An optional trailing `.canon.md` suffix MUST be accepted and stripped during normalization for both exact references and globs.
    * **Glob Matching:** Selectors support standard glob syntax (`*`, `**`, `{alt1,alt2}`) without implicit directory-prefix expansion; subtrees MUST be matched explicitly using `/*` or `/**`.
  * **`exhibits:` (OPTIONAL):** A single path glob string (coerced to a 1-element list) or list of path globs relative to `<scope>/`, evaluated as logical OR:
    * **Omitted `exhibits:`** matches unconditionally across all exhibit planes (including metadata-only filings and plenary `--all-canons` discovery). To enable an `extended:` pack repository-wide, authors SHOULD omit `exhibits:` (since canons already declare their own `trigger-policy-chain:`).
    * **Present `exhibits:`** filters matching file exhibits only—use it to narrow activation or denial to specific paths. A canon is dropped only if zero triggered exhibits survive policy filtering. Note that `exhibits:`-scoped rules are skipped during unconditional non-file-anchored evaluations (`--all-canons`, metadata-only filings, and `apprise --intent`).
* **`survey-context-chain:`** Ordered list of repository-identity context entries evaluated top-to-bottom (first match wins) for the `survey` stage. Each entry MUST be a mapping specifying:
  * **Action & Path Selector (REQUIRED):** Exactly one action key—`allow` or `deny`—whose value is a non-empty `<scope>/`-relative path glob string or the sentinel `all` (matching every file under `<scope>/`).
  * **No Auxiliary Keys:** `survey-context-chain:` entries MUST NOT declare `exhibits:` or other auxiliary keys.
  * **Built-In Root Default Stack:** When a candidate file falls through all enclosing `survey-context-chain:` scopes without matching, it falls through to the built-in root default allowlist (`README.md`, `README.txt`, `README`, `llms.txt`, `Cargo.toml`, `package.json`, `pyproject.toml`, `go.mod`) and defaults to `deny` otherwise.
* **Additive Exclusions:** Path exclusions declared via `exhibits:` or `survey-context-chain:` MUST remain additive on top of built-in default noise exclusions (e.g., `.git`, `node_modules`, build outputs).
* **Fail-Fast Schema Validation:** Implementations MUST fail fast (CLI exit code `2`) if any discovered `.canons/policy-chains.yaml` contains:
  * Malformed YAML or a non-mapping root document.
  * Unrecognized top-level or rule keys, including clerk runtime credential/provider/budget keys (`providers`, `defaults`, `nodes`, `apiKey`, `reasoning_budget`, `max_file_chars`, `max_total_chars`, etc.).
  * Rule entries missing both `allow` and `deny`, or combining both `allow` and `deny` in the same entry.
  * `allow: all` in `canon-policy-chain:`, with targeted remediation explaining why (`extended:` contains opt-in and potentially mutually incompatible packs) and recommending `allow: default` plus explicit `allow: "extended:<pack>/**"` selectors.
  * Unrecognized `<prefix>:` realm prefixes in `canon-policy-chain:` selectors (any `:` appearing before the first `/` or `\`, such as `standards:`, `inline:`, `ext:`, or `tag:`/`inspect:` deferred prefixes), with actionable remediation listing valid prefixes (`standard:`, `extended:`, `parents:`), noting `inline:` is CLI-only, and suggesting close prefix typos.
  * Bare embedded-realm domain selectors in `canon-policy-chain:` containing no `/` and no glob metacharacters (`*`, `?`, `[`, `{`)—such as `standard:cli` or `extended:readme-authoring`—which structurally match zero `<domain>/<stem>` embedded canons, with remediation directing the author to `<realm>:<domain>/**` (or `<realm>:<domain>/*`).
  * Empty or syntactically invalid glob patterns in canon selectors, `exhibits:`, or `survey-context-chain:`.
  * Leading `/` absolute paths or directory traversal (`../`) in canon selectors, `exhibits:`, or `survey-context-chain:`.
* **Zero-Match Embedded-Selector Warnings:** When a syntactically valid `standard:` or `extended:` selector in `canon-policy-chain:` matches zero canons in its embedded catalog, implementations MUST NOT fail fast (preserving cross-version compatibility), and SHOULD emit a non-fatal diagnostic warning during `discover` and `validate` with actionable remediation: suggesting `<realm>:**` for `<realm>:*`, cross-checking the sibling embedded realm (`extended:` vs. `standard:`) to recommend the exact sibling selector when `<domain>` exists there, providing edit-distance domain suggestions plus the valid domain list for unknown domains, and providing edit-distance stem suggestions when `<domain>` is valid.

### 7.3 Evaluation Semantics & Monorepo Cascading

* **Ordered First-Match-Wins Chain & Realm Fall-Through Defaults:**
  * `canon-policy-chain:` rules evaluate in declaration order over `(canon, exhibit)` pairs, stopping at the **first matching rule**. When no rule matches across all enclosing scopes, fall-through defaults depend on the canon's realm:
    * `local` and `standard:` canons fall through to implicit **`allow`**.
    * `extended:` canons fall through to implicit **`deny`**.
  * `survey-context-chain:` rules evaluate in declaration order over candidate workspace files, stopping at the **first matching rule**, falling through to the built-in root default allowlist (`README.md`, `README.txt`, `README`, `llms.txt`, `Cargo.toml`, `package.json`, `pyproject.toml`, `go.mod`), and defaulting to **`deny`** otherwise.
* **Implicit Lexical Cascade (Nearest-Scope-First):**
  * For any target file exhibit or candidate survey file under `<scope>/`, rules evaluate in order `[child <scope>/.canons/policy-chains.yaml -> parent ... -> root .canons/policy-chains.yaml -> realm/chain default]`, stopping at the first match.
  * When no file exhibit anchors `canon-policy-chain:` evaluation (metadata-only filings, `--all-canons`, or `apprise --intent`), rules anchor at the canon's own scope (`[<canon-scope>/.canons/policy-chains.yaml -> ancestor ... -> root .canons/policy-chains.yaml -> realm default]`, where global, `standard:*`, and `extended:*` canons have `<canon-scope>` equal to the repository root). Consequently, an `allow: "extended:..."` declared strictly in a child scope applies to file-triggered runs under that child scope, not root-anchored plenary runs.
* **Fall-Through & Subtree Isolation Without `root: true`:**
  * A child policy file with targeted rules overrides matching items and falls through to ancestor policy files for everything else.
  * A child policy file ending with `- deny: all` halts fall-through completely across all realms (`local`, `standard:`, and `extended:`), isolating vendored or transplanted subtrees (or disabling `survey` cleanly when placed in root `.canons/policy-chains.yaml`).
  * A child policy file ending with `- allow: default` resets default-on realms (`local` + `standard:`) to `allow` without accidentally enabling `extended:` packs (which continue falling through to enclosing scopes and implicit `deny`).

### 7.4 CLI Precedence

Explicit CLI flags MUST take precedence over workspace `.canons/policy-chains.yaml`:

* `--canon <selector>` explicitly overrides `canon-policy-chain:` `deny` rules and default-off realm suppression for the targeted canon(s) (e.g., `--canon extended:readme-authoring` or `--canon 'extended:**'` activates targeted `extended:` canons regardless of workspace policy).
* `--no-standard-canons` excludes `standard:*` canons only (regardless of `allow: "standard:..."` rules in `canon-policy-chain:`) and MUST NOT suppress explicitly enabled `extended:` canons.
* `--standard-canons` remains the positive-polarity corpus-loading toggle (default-on) and does NOT bypass `canon-policy-chain:` `deny` rules.
* `--survey-context <glob>` explicitly replaces `survey-context-chain:` rules and the built-in root default stack for the active invocation.
* `--no-survey-context` explicitly disables repository-identity context collection (producing an empty `.survey` record) regardless of `survey-context-chain:` rules or built-in defaults.

### 7.5 Scoped File-Type Catalogs (`.canons/file-types.yaml`)

Repositories, monorepo subtrees, and canon packs MAY define additional declarative `file-type:` qualifiers in `<scope>/.canons/file-types.yaml`, following the exact same Unified Jurisdiction & Subordination and trust-boundary model as `<scope>/.canons/policy-chains.yaml` ([Section 3.2](#32-workspace-discovery--scoping), [Section 7.1](#71-file-location-scope-boundary--trust-boundary)):

* **Canonical Direct-Child Path & No Nesting:** File-type catalogs MUST reside at `<scope>/.canons/file-types.yaml` as a direct child of a `.canons/` directory (with `<scope>` empty at repository root: `.canons/file-types.yaml`). They are ignored by default canon discovery (`**/.canons/**/*.canon.md`) and exempted from `no-non-canon-files` directory-hygiene warnings. Files named `file-types.yaml` placed inside topical subdirectories under `.canons/` (e.g., `.canons/security/file-types.yaml`) MUST be ignored by registry loading, SHOULD emit a non-fatal diagnostic warning, and are flagged by `no-non-canon-files`.
* **Trusted-Checkout Boundary (`--workspace-state base`):** Under `--workspace-state base`, `<scope>/.canons/file-types.yaml` MUST always be read strictly from the trusted checkout on disk and MUST NOT be patched from untrusted diff streams.
* **Uniform Schema & No-Op Empty Files:** `<scope>/.canons/file-types.yaml` uses the same schema as the built-in catalog ([Section 4.2.3](#42-deterministic-derivation-rules)): optional top-level `file-types:` (mapping lowercase slugs to non-empty `PolicyEntry[]` chains) and optional top-level `aliases:` (mapping lowercase alias keys to canonical slugs visible in that scope). An empty or comment-only file, or empty `file-types: {}` / `aliases: {}`, is a valid no-op.
* **Downward Visibility & Sibling Isolation:**
  * Slugs and aliases defined in `<scope>/.canons/file-types.yaml` are visible to canons in `<scope>/.canons/` and all descendant scopes `<scope>/<subpath>/.canons/`, and are **invisible** to parent scopes and sibling scopes.
  * Child `<scope>/.canons/file-types.yaml` definitions MAY compose on top of built-in and ancestor-scope slugs via `file-type:` references, and chain-inferred subsumption (`subsumes`) applies transitively across the merged scope catalog.
  * Disjoint sibling scopes (e.g., `packages/api/.canons/file-types.yaml` and `packages/web/.canons/file-types.yaml`) are isolated and MAY independently define the same local slug or alias name with different rules.
  * Embedded `standard:*` and `extended:*` canons ALWAYS evaluate against the immutable built-in catalog alone; root-scoped `inline:*` canons see root `.canons/file-types.yaml` in addition to built-ins.
* **Defining-Scope Glob Anchoring:** Path globs in `<def-scope>/.canons/file-types.yaml` MUST be evaluated strictly relative to `<def-scope>/` (with the built-in catalog anchored at repository root `""`). Authors who want a pattern to match recursively across descendant scopes MUST opt in explicitly via a `**/` prefix (e.g., `**/*.proto`, `**/gen/**`). Leading `/` absolute paths and `../` directory traversal segments MUST be rejected fail-fast (exit code `2`).
* **Immutability & Non-Shadowing (Fail-Fast Exit Code `2`):** Built-in and ancestor-scope `file-type:` vocabularies are strictly immutable. Implementations MUST fail fast with CLI exit code `2` if any discovered `<scope>/.canons/file-types.yaml`:
  * Contains malformed YAML, unrecognized top-level keys (anything other than `file-types` or `aliases`), invalid slug/alias syntax, empty chains, invalid policy entries, leading `/`, or `../` traversal.
  * Redefines or shadows any built-in or ancestor-scope `file-type` slug or alias (in either `file-types:` or `aliases:`), or declares a local alias colliding with a local slug.
  * References an unknown `file-type:` slug (not present in built-ins, visible ancestor scopes, or the current file) or forms a cycle in the `file-type:` dependency graph.

### 7.6 Scoped Semantic-Class Catalogs (`.canons/semantic-classes.yaml`)

Repositories, monorepo subtrees, and canon packs MAY define additional declarative `semantic-class:` definitions and validator aliases in `<scope>/.canons/semantic-classes.yaml`, following the exact same Unified Jurisdiction & Subordination and trust-boundary model as `<scope>/.canons/file-types.yaml` ([Section 7.5](#75-scoped-file-type-catalogs-canonsfile-typesyaml)):

* **Canonical Direct-Child Path & No Nesting:** Semantic-class catalogs MUST reside at `<scope>/.canons/semantic-classes.yaml` as a direct child of a `.canons/` directory (with `<scope>` empty at repository root: `.canons/semantic-classes.yaml`). They are ignored by default canon discovery (`**/.canons/**/*.canon.md`) and exempted from `no-non-canon-files` directory-hygiene warnings. Files named `semantic-classes.yaml` placed inside topical subdirectories under `.canons/` (e.g., `.canons/security/semantic-classes.yaml`) MUST be ignored by registry loading, SHOULD emit a non-fatal diagnostic warning, and are flagged by `no-non-canon-files`.
* **Trusted-Checkout Boundary (`--workspace-state base`):** Because semantic-class descriptions are interpolated directly into discriminative classification prompts, under `--workspace-state base`, `<scope>/.canons/semantic-classes.yaml` MUST always be read strictly from the trusted checkout on disk and MUST NOT be patched from untrusted diff streams.
* **Uniform Schema & No-Op Empty Files:** `<scope>/.canons/semantic-classes.yaml` uses the same schema as the built-in catalog ([Section 4.2.3](#42-deterministic-derivation-rules)): optional top-level `semantic-classes:` (mapping lowercase `<axis>:<slug>` keys using `[a-z0-9-]` to non-empty description strings) and optional top-level `aliases:` (mapping non-empty lowercase alias keys to canonical slugs visible in that scope—built-in, ancestor, or local). An empty or comment-only file, an alias-only file, or empty `semantic-classes: {}` / `aliases: {}` is valid.
* **Downward Visibility & Sibling Isolation:**
  * Slugs and aliases defined in `<scope>/.canons/semantic-classes.yaml` merge downward into per-scope catalog views visible to canons in `<scope>/.canons/` and all descendant scopes `<scope>/<subpath>/.canons/`, and are **invisible** to parent scopes and sibling scopes.
  * Disjoint sibling scopes (e.g., `packages/api/.canons/semantic-classes.yaml` and `packages/web/.canons/semantic-classes.yaml`) are isolated and MAY independently define the same local slug or alias name with different descriptions.
  * Embedded `standard:*` and `extended:*` canons ALWAYS resolve against the immutable built-in catalog alone; root-scoped `inline:*` canons see root `.canons/semantic-classes.yaml` in addition to built-ins.
  * Because a canon in scope `<scope>` only matches exhibits within `<scope>/` and ancestor/built-in slugs are strictly immutable, every `(exhibit, slug)` pair demanded in pipeline mode resolves unambiguously against the exhibit's enclosing scope chain without collision.
* **Immutability & Non-Shadowing (Fail-Fast Exit Code `2`):** Built-in and ancestor-scope `semantic-class:` vocabularies are strictly immutable. Implementations MUST fail fast with CLI exit code `2` during discovery, validation, and standalone classification if any discovered `<scope>/.canons/semantic-classes.yaml`:
  * Contains malformed YAML, unrecognized top-level keys (anything other than `semantic-classes` or `aliases`), invalid `<axis>:<slug>` or alias syntax, or empty/non-string descriptions.
  * Redefines or shadows any built-in or ancestor-scope `semantic-class` slug or alias (in either `semantic-classes:` or `aliases:`), declares a local alias colliding with a local slug, or declares an alias targeting an unknown slug not visible in that scope.

### 7.7 Extensibility (Informative)

To keep v1 focused while preserving clean forward compatibility, the following capabilities are deferred to future specification revisions and MUST NOT be accepted as silent no-ops in v1:

* `tag:` and `inspect:` canon selectors, and fielded/plane exhibit queries (e.g., `plane=commit_messages`).
* `file_bytes` exhibit plane for raw byte and multimodal file inspection (orthogonal to `content-class: text | binary` in `trigger-policy-chain:`).
* `validate:` static lint rule severity overrides (`error` / `warn` / `off`).
* `packs:` external rule pack mounting.
