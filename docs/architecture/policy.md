# Workspace Policy Chains & Evaluation

**Status:** Authoritative Architectural Standard  
**Domain Concept:** Cross-Cutting Declarative Workspace Policy Chains, Trust Boundaries & Nearest-Scope-First Lexical Cascading

---

## 1. Architectural Role & Cross-Cutting Scope

Canon Clerk separates **declarative repository policy** (version-controlled rules governing which canons or workspace context artifacts apply to a repository or monorepo subtree) from **clerk runtime configuration** (user-level provider credentials, endpoint URLs, model bindings, and execution budgets).

This document is the single authoritative architectural contract for how `<scope>/.canons/policy-chains.yaml` files are discovered, isolated from untrusted inputs and runtime secrets, validated fail-fast, and evaluated via ordered `allow`/`deny` chains across independent DAG feeder branches. Its wire formats and conventions anchor to established external standards and precedents:
- **YAML 1.2** for declarative `<scope>/.canons/policy-chains.yaml` policy files.
- **XDG Base Directory Specification** (`$XDG_CONFIG_HOME`) and **RFC 8259 (JSON)** for workspace-external runtime configuration (`~/.config/canon-clerk/config.json`).
- **POSIX.1** (and GNU/BSD CLI exit-status conventions) for workspace-relative POSIX paths, owner-only `0600`/`0400` secret file permissions, and exit code `2` usage/schema validation failures.
- **Ordered ACL / packet-filter chain precedent** (such as `iptables`/netfilter first-match-wins `allow`/`deny` evaluation with scope fall-through) and **`.gitignore` / POSIX glob** precedent for nearest-scope-first path filtering.
- **RE2 / Rust `regex` linear-time finite-automaton syntax** (with inline `(?i)`/`(?m)`/`(?s)` flags), **UTF-8 (RFC 3629) case-sensitive literal substring matching**, **GitHub Linguist / `pre-commit`/`identify` composable `file-type:` classification** extended with **Canon Clerk role-based traits** (such as `ci-config` and `test-code`), and first-class leaf modifiers **`match-shebang:`** (UNIX/POSIX `#!` interpreter directive and `env(1)` conventions) and **`content-class:`** (`text` | `binary` via Git's `buffer_is_binary` 8 KiB NUL-byte / `pre-commit`/`identify` / UTF-8 RFC 3629 prefix-sniffing heuristic) for optional riders on `trigger-policy-chain:` entries.

Related internal contracts reside in:
- **[`SPEC.md` §7](../../SPEC.md#7-workspace-policy-chains-canonspolicy-chainsyaml):** Normative file format, `canon-policy-chain:` and `survey-context-chain:` selector grammars, validation rules, and CLI precedence.
- **[`nodes/discover.md`](nodes/discover.md):** Branch A `discover` consumption of `canon-policy-chain:` and `.discovery.policy_files` provenance.
- **[`nodes/survey.md`](nodes/survey.md):** Branch C `survey` consumption of `survey-context-chain:`, built-in root default allowlist fall-through, and `.survey.policy_files` provenance.
- **[`nodes/configure.md`](nodes/configure.md):** Branch B `configure` user-level runtime configuration (`~/.config/canon-clerk/config.json`) and workspace-external credential isolation.
- **[`nodes/validate.md`](nodes/validate.md):** Branch A `validate` directory hygiene (`no-non-canon-files`) permitting direct `<scope>/.canons/policy-chains.yaml` files while flagging stray or nested non-`.md` files under `.canons/`.
- **[`exhibits.md`](exhibits.md):** `--workspace-state base` in-memory patch overlay and the policy trust boundary.

---

## 2. Repo-Content Policy vs. Clerk Runtime Configuration

A strict architectural boundary separates workspace-resident declarative policy from workspace-external clerk runtime configuration:

| Dimension | Workspace Policy Chains (`<scope>/.canons/policy-chains.yaml`) | Clerk Runtime Configuration (`~/.config/canon-clerk/config.json`, Env, CLI) |
| :--- | :--- | :--- |
| **Location** | Inside the repository at `<scope>/.canons/policy-chains.yaml` (version-controlled). | Strictly outside the repository workspace (`$XDG_CONFIG_HOME/canon-clerk/config.json` / `~/.config/canon-clerk/config.json`, environment variables, CLI flags). |
| **Authority** | Declarative repository-content policy chains (`canon-policy-chain:` and `survey-context-chain:`) scoping canons, workspace exhibits, and repository-identity survey files. | Operational clerk knobs: provider profiles, API keys, endpoint `baseUrl`s, model bindings, reasoning controls, retry/concurrency limits, and character/line budgets (`max_file_chars`, `max_total_chars`). |
| **Trust Model** | Read strictly from the trusted checkout on disk; never patched from untrusted diff streams under `--workspace-state base`. | Owner-only (`0600`/`0400` on POSIX) local host secrets; never serialized into `Caseload` artifacts or read from inside the repository. |
| **Cross-Contamination** | Runtime credential, provider, model, or budget keys in `policy-chains.yaml` fail fast with exit code `2`. | Workspace `config.json` files inside the repository fail fast with exit code `2`. |

---

## 3. Scoped Discovery, Containment & Trust Boundaries

All DAG stages consuming workspace policy share a single deterministic discovery and trust-boundary contract:

1. **Canonical Direct-Child Path:** Policy files reside strictly at `<scope>/.canons/policy-chains.yaml` as a direct child of a `.canons/` directory (with `<scope>` empty at the repository root: `.canons/policy-chains.yaml`). Alternate filenames (such as `.canons/config.yaml`, `config.yml`, `policy-chains.yml`, `.canon-clerk.yaml`, or root-level files) are never loaded.
2. **Workspace-Root Containment:** Discovery traverses strictly within the workspace / Git repository root (respecting default noise exclusions such as `.git`, `.bare`, `node_modules`, `dist`, `.turbo`, `target`) and never ascends above the workspace root.
3. **No Nesting Inside `.canons/`:** Files named `policy-chains.yaml` placed inside topical subdirectories under `.canons/` (for example, `.canons/security/policy-chains.yaml`) are ignored by policy evaluation and emit a non-fatal diagnostic warning to `stderr` / telemetry without mutating the `Caseload` envelope.
4. **Trusted-Checkout Boundary (`--workspace-state base`):** When evaluating untrusted changes against a trusted base checkout (such as GitHub Actions `pull_request_target` with `--workspace-state base`), `<scope>/.canons/policy-chains.yaml` is always read strictly from the trusted checkout on disk and is never overlaid with patches from `.intake.diffs`. This prevents untrusted pull requests from injecting `- deny: all` to bypass enforcement.
5. **Deterministic Provenance:** Discovered direct `<scope>/.canons/policy-chains.yaml` paths are recorded in stable lexicographical POSIX order on the consuming stage's `Caseload` namespace (for example, `.discovery.policy_files`), omitted when empty.

---

## 4. Fail-Fast Validation Contract

Every discovered `<scope>/.canons/policy-chains.yaml` file is parsed and validated eagerly before evaluation. Any violation halts execution immediately with **CLI exit code `2`**:

- **Document Structure:** Must be valid UTF-8 YAML whose root document is a mapping (an empty document, comment-only file, or empty chain sequence is a valid no-op).
- **Strict Key Allowlist:** Unrecognized top-level or entry keys fail fast. Forbidden clerk runtime keys—including provider/credential keys (`providers`, `defaults`, `nodes`, `apiKey`, `api_key`, `baseUrl`, `model`, `models`, `credentials`, `thinking_level`, `reasoning_budget`) and deferred future keys (`validate`, `packs`)—emit targeted remediation diagnostics.
- **Entry Polarity:** Each chain entry must declare exactly one action (`allow` or `deny`) with a non-empty selector string; entries omitting both or combining both fail fast.
- **Scope Containment & Glob Validity:** Leading `/` absolute paths, `../` directory traversal segments, empty patterns, and syntactically invalid glob expressions in selectors or `exhibits:` filters fail fast.

---

## 5. Ordered Allow/Deny Chains & Nearest-Scope-First Cascading

Policy chains share a uniform evaluation model across monorepo scopes:

```mermaid
flowchart LR
    Target["Target File or Scope Anchor"] --> Child["Nearest Scope<br/><code>&lt;scope&gt;/.canons/policy-chains.yaml</code>"]
    Child -- "no match (fall-through)" --> Parent["Enclosing Ancestor Scopes<br/><code>&lt;parent&gt;/.canons/policy-chains.yaml</code>"]
    Parent -- "no match (fall-through)" --> Root["Repository Root<br/><code>.canons/policy-chains.yaml</code>"]
    Root -- "no match" --> Default["Chain Default<br/><i>(e.g. implicit allow)</i>"]

    Child -. "first match" .-> Decision["Allow / Deny Decision"]
    Parent -. "first match" .-> Decision
    Root -. "first match" .-> Decision
```

1. **First-Match-Wins Within a File:** Rules within a chain evaluate strictly top-to-bottom; the first matching entry determines the outcome (`allow` or `deny`) and terminates evaluation. This same ordered path-chain engine also powers per-canon `trigger-policy-chain:` frontmatter (with an implicit trailing `deny: all` when declared, default `allow: all` when omitted, optional `file-type:` Linguist/`identify` qualifiers, optional `match-shebang:` line-1 `#!` interpreter matchers, optional `content-class:` (`text` | `binary`) 8 KiB byte-sniff modifiers, and optional mutually exclusive `match-str:` UTF-8 literal substring or `match-regex:` RE2 / Rust `regex` linear-time content riders evaluated in short-circuit cost order: path/glob → `file-type` → `match-shebang` → `content-class` → `match-str`/`match-regex`; see §1 and [`SPEC.md` §4.2.3](../../SPEC.md#42-deterministic-derivation-rules)).
2. **Nearest-Scope-First Lexical Cascade:**
   - For a file-anchored target under `<scope>/`, evaluation walks scopes from the deepest enclosing directory upward to the repository root: `[<deepest-scope> -> <parent> -> ... -> root -> chain default]`.
   - For non-file-anchored evaluations (such as metadata-only filings or plenary `--all-canons`), evaluation anchors at the subject's own scope (`[<subject-scope> -> <ancestor> -> ... -> root -> chain default]`, with global and `builtin:*` canons anchored at repository root).
3. **Fall-Through & Subtree Isolation:** A child scope with targeted rules overrides matching items and falls through to ancestor scopes for everything else. Placing a terminal `- deny: all` entry in a child scope halts fall-through completely, isolating vendored or transplanted subtrees without requiring a separate sentinel flag.
4. **Scope-Relative Matching:** Path patterns in a `<scope>/.canons/policy-chains.yaml` file (such as `exhibits:` globs) are evaluated strictly relative to `<scope>/` and remain additive on top of built-in default noise exclusions.
5. **CLI Override Precedence:** Explicit CLI selection and exclusion flags (such as `--canon <selector>` and `--no-builtins` for `canon-policy-chain:`, and `--survey-context <glob>` and `--no-survey-context` for `survey-context-chain:`) take precedence over workspace `policy-chains.yaml` rules per [`SPEC.md` §7.4](../../SPEC.md#74-cli-precedence).

---

## 6. Declarative Built-in `file-type:` Catalog & Role Traits

Canon Clerk's built-in `file-type:` vocabulary is defined declaratively in the build-time embedded `builtins/file-types.yaml` catalog (top-level `file-types:` mapping each slug to an ordered first-match-wins `PolicyEntry[]` chain, plus top-level `aliases:` for cold-boot `validate` hints) and is immutable at runtime. Byte-level `text`/`binary` classification is owned exclusively by the `content-class:` leaf modifier rather than `file-type:` tags. The `file-type:` dependency graph is validated to be acyclic, and static tag subsumption (`file_type_subsumes`) is inferred directly from unconditional `allow: all` + `file-type:` edges appearing before any `deny` in a chain (eliminating any separate `parents:` hierarchy). Evaluation preserves strict short-circuit I/O cost order: a zero-I/O static pass over path/glob rules (normalizing only file extensions to lowercase while keeping directory and filename stems case-sensitive), followed by a lazy cached 8 KiB raw-head pass when a chain's outcome depends on `match-shebang:` or `content-class:`, and finally a lazy full UTF-8 content scan (bounded by the 1 MiB ceiling) only when a chain's outcome depends on `match-str:` or `match-regex:` riders.

While the primary `file-type:` vocabulary anchors to GitHub Linguist format classes and `pre-commit`/`identify` language slugs, certain cross-cutting governance domains span multiple underlying file formats at vendor- or tool-mandated locations (for example, CI/CD pipelines span YAML workflows and Groovy `Jenkinsfile`s, and test suites span ecosystem-specific test filenames, test directories, and inline test modules). To avoid copy-pasting boilerplate globs across portable canons without diluting `file-type:` into ad-hoc repo-layout heuristics, Canon Clerk admits **role-based `file-type:` traits** (such as `ci-config` and `test-code` in [`SPEC.md` §4.2.3](../../SPEC.md#42-deterministic-derivation-rules)) strictly under the following inclusion criteria:

1. **Deterministic & Short-Circuit Lazy I/O:** A role trait MUST NOT parse ASTs or invoke external tools. It resolves zero-I/O from static, scope-relative POSIX path and filename rules wherever possible, and MAY fall back to lazy `content-class:` checks or bounded UTF-8 content riders (`match-str:` / `match-regex:`, such as Rust inline `#[cfg(test)]` modules in `test-code`) strictly within the engine's short-circuit I/O cost order.
2. **Platform-, Ecosystem-, or Tool-Mandated Anchors:** Matched patterns MUST correspond to paths, filenames, or test-runner discovery conventions mandated by external platforms, languages, or test runners (e.g., `.github/workflows/*.{yml,yaml}`, `.gitlab-ci.yml`, `Jenkinsfile`, `*_test.*`, `*.{test,spec}.*`, `tests/`, `__tests__/`, `spec/`, and Rust `#[cfg(test)]`), while excluding non-code artifacts (`__snapshots__/`, `fixtures/`, `testdata/`, binary/prose/data/markup files) for `test-code`. Arbitrary repository-layout conventions (such as `scripts/`, `tools/`, `ci/`, `hack/`, or `examples/`) MUST NOT be encoded as `file-type:` traits and remain expressed via explicit path globs in `trigger-policy-chain:`.
3. **Orthogonal Composition:** Role traits compose orthogonally alongside a file's primary format/language classification rather than replacing it (e.g., `.github/workflows/ci.yml` satisfies both `ci-config` and `yaml`/`data`; `tests/foo_test.go` satisfies both `test-code` and `go`/`programming`).
4. **Cold-Read Slug Clarity & Data-Plane Alias Hints:** Canonical role-trait slugs MUST be self-describing on cold read without overloading common directory names. Ambiguous shorthand (such as `ci`, which could be misread as matching a `ci/` scripts directory, or `test`/`tests`, which blur executable test code with fixtures) MUST be registered only in `builtins/file-types.yaml`'s top-level `aliases:` map (`ci` → `ci-config`; `test`, `tests`, `test-file`, `test-source` → `test-code`) rather than as canonical slugs.
