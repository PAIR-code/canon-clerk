# Workspace Policy Chains & Evaluation

**Status:** Authoritative Architectural Standard  
**Domain Concept:** Cross-Cutting Declarative Workspace Policy Chains, Trust Boundaries & Nearest-Scope-First Lexical Cascading

---

## 1. Architectural Role & Cross-Cutting Scope

Canon Clerk separates **declarative repository policy** (version-controlled rules governing which canons or workspace context artifacts apply to a repository or monorepo subtree) from **clerk runtime configuration** (user-level provider credentials, endpoint URLs, model bindings, and execution budgets).

The policy engine discovers `<scope>/.canons/policy-chains.yaml` files deterministically, isolates them from untrusted inputs and runtime secrets, validates them fail-fast, and evaluates ordered `allow`/`deny` chains across independent DAG feeder branches. Wire formats and conventions anchor to established external standards and precedents:
- **YAML 1.2** for declarative `<scope>/.canons/policy-chains.yaml` policy files.
- **XDG Base Directory Specification** (`$XDG_CONFIG_HOME`) and **RFC 8259 (JSON)** for workspace-external runtime configuration (`~/.config/canon-clerk/config.json`).
- **POSIX.1** (and GNU/BSD CLI exit-status conventions) for workspace-relative POSIX paths, owner-only `0600`/`0400` secret file permissions, and exit code `2` usage/schema validation failures.
- **Ordered ACL / packet-filter chain precedent** (such as `iptables`/netfilter first-match-wins `allow`/`deny` evaluation with scope fall-through) and **`.gitignore` / POSIX glob** precedent for nearest-scope-first path filtering.
- **RE2 / Rust `regex` linear-time finite-automaton syntax** (with inline `(?i)`/`(?m)`/`(?s)` flags), **UTF-8 (RFC 3629) case-sensitive literal substring matching**, **GitHub Linguist / `pre-commit`/`identify` composable `file-type:` classification** extended with **Canon Clerk role-based traits** (such as `canon`, `ci-config`, and `test-code`), and first-class leaf modifiers **`match-shebang:`** (UNIX/POSIX `#!` interpreter directive and `env(1)` conventions) and **`content-class:`** (`text` | `binary` via Git's `buffer_is_binary` 8 KiB NUL-byte / `pre-commit`/`identify` / UTF-8 RFC 3629 prefix-sniffing heuristic) for optional riders on `trigger-policy-chain:` entries.

Related internal contracts reside in:
- **[`SPEC.md` §7](../../SPEC.md#7-workspace-policy-chains-canonspolicy-chainsyaml):** Normative file format, `canon-policy-chain:` and `survey-context-chain:` selector grammars, validation rules, and CLI precedence.
- **[`nodes/discover.md`](nodes/discover.md):** [Filing Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) `discover` consumption of `canon-policy-chain:` and `.discovery.policy_files` provenance.
- **[`nodes/survey.md`](nodes/survey.md):** [Survey Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) `survey` consumption of `survey-context-chain:`, built-in root default allowlist fall-through, and `.survey.policy_files` provenance.
- **[`nodes/census.md`](nodes/census.md):** [Inventory Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) `census` consumption of scoped `<scope>/.canons/file-types.yaml` catalog overlays and `.census.file_type_files` provenance.
- **[`nodes/configure.md`](nodes/configure.md):** [Environment Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) `configure` user-level runtime configuration (`~/.config/canon-clerk/config.json`) and workspace-external credential isolation.
- **[`nodes/validate.md`](nodes/validate.md):** [Filing Feeder](overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) `validate` directory hygiene (`no-non-canon-files`) permitting direct `<scope>/.canons/policy-chains.yaml` files while flagging stray or nested non-`.md` files under `.canons/`.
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

All DAG stages consuming workspace policy (`policy-chains.yaml`), scoped file-type catalogs (`file-types.yaml`), or scoped semantic-class catalogs (`semantic-classes.yaml`) share a single deterministic discovery and trust-boundary contract:

1. **Canonical Direct-Child Path:** Workspace policy files reside strictly at `<scope>/.canons/policy-chains.yaml`, scoped file-type catalogs reside strictly at `<scope>/.canons/file-types.yaml`, and scoped semantic-class catalogs reside strictly at `<scope>/.canons/semantic-classes.yaml` as direct children of a `.canons/` directory (with `<scope>` empty at the repository root). Alternate filenames (such as `.canons/config.yaml`, `config.yml`, `policy-chains.yml`, `file-types.yml`, `semantic-classes.yml`, `.canon-clerk.yaml`, or root-level files) are never loaded.
2. **Workspace-Root Containment:** Discovery traverses strictly within the workspace / Git repository root (respecting default noise exclusions such as `.git`, `.bare`, `node_modules`, `dist`, `.turbo`, `target`) and never ascends above the workspace root.
3. **No Nesting Inside `.canons/`:** Files named `policy-chains.yaml`, `file-types.yaml`, or `semantic-classes.yaml` placed inside topical subdirectories under `.canons/` (for example, `.canons/security/policy-chains.yaml`, `.canons/security/file-types.yaml`, or `.canons/security/semantic-classes.yaml`) are ignored by policy and catalog registry evaluation and emit a non-fatal diagnostic warning to `stderr` / telemetry without mutating the `Caseload` envelope.
4. **Trusted-Checkout Boundary (`--workspace-state base`):** When evaluating untrusted changes against a trusted base checkout (such as GitHub Actions `pull_request_target` with `--workspace-state base`), `<scope>/.canons/policy-chains.yaml`, `<scope>/.canons/file-types.yaml`, and `<scope>/.canons/semantic-classes.yaml` are always read strictly from the trusted checkout on disk and are never overlaid with patches from `.intake.diffs`. This prevents untrusted pull requests from injecting `- deny: all`, tampering with custom `file-type:` definitions, or injecting prompt text via semantic-class descriptions.
5. **Deterministic Provenance:** Discovered direct `<scope>/.canons/policy-chains.yaml` paths are recorded in stable lexicographical POSIX order on the consuming stage's `Caseload` namespace (for example, `.discovery.policy_files`), discovered direct `<scope>/.canons/file-types.yaml` paths are recorded in `.discovery.file_type_files`, and discovered direct `<scope>/.canons/semantic-classes.yaml` paths are recorded in `.discovery.semantic_class_files`, each omitted when empty.

---

## 4. Fail-Fast Validation Contract

Every discovered `<scope>/.canons/policy-chains.yaml` file is parsed and validated eagerly before evaluation. Any violation halts execution immediately with **CLI exit code `2`**:

- **Document Structure:** Must be valid UTF-8 YAML whose root document is a mapping (an empty document, comment-only file, or empty chain sequence is a valid no-op).
- **Strict Key Allowlist:** Unrecognized top-level or entry keys fail fast. Forbidden clerk runtime keys—including provider/credential keys (`providers`, `defaults`, `nodes`, `apiKey`, `api_key`, `baseUrl`, `model`, `models`, `credentials`, `thinking_level`, `reasoning_budget`) and deferred future keys (`validate`, `packs`)—emit targeted remediation diagnostics.
- **Entry Polarity & `allow: all` Guardrail:** Each chain entry must declare exactly one action (`allow` or `deny`) with a non-empty selector string; entries omitting both or combining both fail fast. In `canon-policy-chain:`, `allow: all` fails fast with targeted remediation explaining that `extended:` contains opt-in and potentially mutually incompatible packs and recommending `allow: default` plus explicit `allow: "extended:<pack>/**"` selectors (`allow: all` remains valid in path-based `trigger-policy-chain:` and `survey-context-chain:`).
- **Realm Prefix & Bare-Domain Guardrails:** In `canon-policy-chain:`, any selector with an unrecognized `<prefix>:` before the first `/` or `\` (such as `standards:`, `ext:`, `inline:`, or deferred `tag:`/`inspect:`) fails fast with valid-prefix remediation (`standard:`, `extended:`, `parents:`) and edit-distance hints (`inline:` notes CLI-only status). Bare embedded-realm domain selectors without `/` or glob metacharacters (`*`, `?`, `[`, `{`)—such as `standard:cli` or `extended:readme-authoring`—fail fast directing the author to `<realm>:<domain>/**` (or `<realm>:<domain>/*`).
- **Scope Containment & Glob Validity:** Leading `/` absolute paths, `../` directory traversal segments, empty patterns, and syntactically invalid glob expressions in selectors or `exhibits:` filters fail fast.
- **Zero-Match Embedded-Selector Diagnostics (Non-Fatal):** Valid `standard:` and `extended:` selectors in `canon-policy-chain:` that match zero canons in their compile-time embedded registries do not fail fast (preserving forward/backward compatibility across binary versions), and emit non-fatal warnings in `discover` (`tracing::warn!`) and `validate` (line-anchored `unmatched-standard-selector` / `unmatched-extended-selector` `CodeAnnotation`s) with `<realm>:*` → `<realm>:**` guidance, cross-realm sibling checks (using disjoint domains to suggest `extended:<domain>/**` or `standard:<domain>/**` when `<domain>` lives in the sibling realm), edit-distance domain suggestions plus valid embedded domains, and edit-distance stem suggestions when the domain is valid.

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

1. **First-Match-Wins Within a File:** Rules within a chain evaluate strictly top-to-bottom; the first matching entry determines the outcome (`allow` or `deny`) and terminates evaluation. This same ordered path-chain engine also powers per-canon `trigger-policy-chain:` frontmatter (with an implicit trailing `deny: all` when declared, default `allow: all` when omitted, optional `file-type:` Linguist/`identify` qualifiers, optional `match-shebang:` line-1 `#!` interpreter matchers, optional `content-class:` (`text` | `binary`) 8 KiB byte-sniff modifiers, optional mutually exclusive `match-str:` UTF-8 literal substring or `match-regex:` RE2 / Rust `regex` linear-time content riders, and optional `semantic-class:` lazy discriminative genre modifiers evaluated in short-circuit cost order: path/glob → `file-type` → `match-shebang` → `content-class` → `match-str`/`match-regex` → `semantic-class`; see §1, [`nodes/classify.md`](nodes/classify.md), and [`SPEC.md` §4.2.3](../../SPEC.md#42-deterministic-derivation-rules)). `semantic-class:` is strictly prohibited inside `file-types.yaml` catalogs so `file-type:` stays 100% deterministic and offline.
2. **Nearest-Scope-First Lexical Cascade & Realm Fall-Through Defaults:**
   - For a file-anchored target under `<scope>/`, evaluation walks scopes from the deepest enclosing directory upward to the repository root: `[<deepest-scope> -> <parent> -> ... -> root -> realm/chain default]`.
   - For non-file-anchored evaluations (such as metadata-only filings, plenary `--all-canons`, or `apprise --intent`), evaluation anchors at the subject's own scope (`[<subject-scope> -> <ancestor> -> ... -> root -> realm/chain default]`, with global, `standard:*`, and `extended:*` canons anchored at repository root).
   - In `canon-policy-chain:`, unmatched `local` and `standard:` canons fall through to implicit `allow`, whereas unmatched `extended:` canons fall through to implicit `deny`. The `default` selector matches default-on realms (`local`, `parents:`, `standard:`) while letting `extended:` fall through; `all` matches every realm including `extended:`.
3. **Fall-Through & Subtree Isolation:** A child scope with targeted rules overrides matching items and falls through to ancestor scopes for everything else. Placing a terminal `- deny: all` entry in a child scope halts fall-through completely across all realms (`local`, `standard:`, and `extended:`), isolating vendored or transplanted subtrees without requiring a separate sentinel flag; placing `- allow: default` resets default-on realms without enabling `extended:` packs.
4. **Scope-Relative Matching:** Path patterns in a `<scope>/.canons/policy-chains.yaml` file (such as `exhibits:` globs) are evaluated strictly relative to `<scope>/` and remain additive on top of built-in default noise exclusions.
5. **CLI Override Precedence:** Explicit CLI selection and exclusion flags (such as `--canon <selector>` and `--no-standard-canons` for `canon-policy-chain:`, and `--survey-context <glob>` and `--no-survey-context` for `survey-context-chain:`) take precedence over workspace `policy-chains.yaml` rules per [`SPEC.md` §7.4](../../SPEC.md#74-cli-precedence).

---

## 6. Declarative Built-in `file-type:` Catalog & Role Traits

Canon Clerk's built-in `file-type:` vocabulary is defined declaratively in the build-time embedded `canons/file-types.yaml` catalog (top-level `file-types:` mapping each slug to an ordered first-match-wins `PolicyEntry[]` chain, plus top-level `aliases:` for cold-boot `validate` hints) and is immutable at runtime. Byte-level `text`/`binary` classification is owned exclusively by the `content-class:` leaf modifier rather than `file-type:` tags. The `file-type:` dependency graph is validated to be acyclic, and static tag subsumption (`file_type_subsumes`) is inferred directly from unconditional `allow: all` + `file-type:` edges appearing before any `deny` in a chain (eliminating any separate `parents:` hierarchy). Evaluation preserves strict short-circuit I/O cost order: a zero-I/O static pass over path/glob rules (normalizing only file extensions to lowercase while keeping directory and filename stems case-sensitive), followed by a lazy cached raw-head pass when a chain's outcome depends on `match-shebang:` or `content-class:`, and finally a lazy bounded UTF-8 content scan only when a chain's outcome depends on `match-str:` or `match-regex:` riders (see [`SPEC.md` §4.2.3](../../SPEC.md#42-deterministic-derivation-rules) for scan ceilings).

While the primary `file-type:` vocabulary anchors to GitHub Linguist format classes and `pre-commit`/`identify` language slugs, certain cross-cutting governance domains span multiple underlying file formats at vendor- or tool-mandated locations (for example, CI/CD pipelines span YAML workflows and Groovy `Jenkinsfile`s, and test suites span ecosystem-specific test filenames, test directories, and inline test modules). To avoid copy-pasting boilerplate globs across portable canons without diluting `file-type:` into ad-hoc repo-layout heuristics, Canon Clerk admits **role-based `file-type:` traits** (such as `canon`, `ci-config`, and `test-code` in [`SPEC.md` §4.2.3](../../SPEC.md#42-deterministic-derivation-rules)) strictly under the following inclusion criteria:

1. **Deterministic & Short-Circuit Lazy I/O:** A role trait MUST NOT parse ASTs or invoke external tools. It resolves zero-I/O from static, scope-relative POSIX path and filename rules wherever possible, and MAY fall back to lazy `content-class:` checks or bounded UTF-8 content riders (`match-str:` / `match-regex:`, such as Rust inline `#[cfg(test)]` modules in `test-code`) strictly within the engine's short-circuit I/O cost order.
2. **Platform-, Ecosystem-, or Tool-Mandated Anchors:** Matched patterns MUST correspond to paths, filenames, or test-runner discovery conventions mandated by external platforms, languages, or test runners (for example, `*.canon.md` canon definitions for `canon`, CI platform manifests for `ci-config`, or standard test-runner naming, test directories, and inline test markers for `test-code`, while excluding non-code artifacts such as snapshots, fixtures, and non-code formats). Arbitrary repository-layout conventions (such as `scripts/`, `tools/`, `ci/`, `hack/`, or `examples/`) MUST NOT be encoded as `file-type:` traits and remain expressed via explicit path globs in `trigger-policy-chain:`.
3. **Orthogonal Composition:** Role traits compose orthogonally alongside a file's primary format/language classification rather than replacing it (e.g., `.canons/rule.canon.md` satisfies both `canon` and `markdown`/`prose`; `.github/workflows/ci.yml` satisfies both `ci-config` and `yaml`/`data`; `tests/foo_test.go` satisfies both `test-code` and `go`/`programming`).
4. **Cold-Read Slug Clarity & Data-Plane Alias Hints:** Canonical role-trait slugs MUST be self-describing on cold read without overloading common directory names. Ambiguous shorthand (such as `ci`, which could be misread as matching a `ci/` scripts directory, or `tests`, which blurs executable test code with fixtures) MUST be registered only in `canons/file-types.yaml`'s top-level `aliases:` map (e.g., `ci` → `ci-config`, `tests` → `test-code`) rather than as canonical slugs.

### Scoped Workspace File-Type Catalogs (`<scope>/.canons/file-types.yaml`)

Repositories and monorepo subtrees may extend the built-in `file-type:` vocabulary via `<scope>/.canons/file-types.yaml` ([`SPEC.md` §7.5](../../SPEC.md#75-scoped-file-type-catalogs-canonsfile-typesyaml)) using the same YAML 1.2 `file-types:` + optional `aliases:` schema (with empty/comment-only files treated as valid no-ops):

1. **Downward Visibility & Sibling Isolation:** Types and aliases declared in `<scope>/.canons/file-types.yaml` are merged downward into per-scope catalog views visible to canons in `<scope>/.canons/` and descendant scopes, while remaining invisible to parent and sibling scopes. Sibling scopes may independently define colliding local slugs or aliases without conflict. Embedded `standard:*` and `extended:*` canons always evaluate against the immutable built-in catalog alone, while root-scoped `inline:*` canons see root `.canons/file-types.yaml`.
2. **Defining-Scope Glob Anchoring:** Every POSIX path glob in `<def-scope>/.canons/file-types.yaml` evaluates strictly relative to `<def-scope>/` (with the built-in catalog anchored at repository root `""`). Recursive matching across descendant scopes is opt-in via a `**/` glob prefix. Leading `/` and `../` traversal fail fast with exit code `2`.
3. **Immutability & Fail-Fast Validation (Exit Code `2`):** Built-in and ancestor-scope slugs and aliases are immutable; any `<scope>/.canons/file-types.yaml` that shadows a built-in or ancestor slug/alias, references an unknown slug, forms a dependency cycle, or violates schema/containment rules fails fast in `discover` / `validate` / `census` with exit code `2`. Child scopes may compose on top of built-in and ancestor slugs, and chain-inferred subsumption and static occlusion checks operate over each canon scope's resolved catalog.

### Scoped Workspace Semantic-Class Catalogs (`<scope>/.canons/semantic-classes.yaml`)

Repositories and monorepo subtrees may extend the built-in `semantic-class:` vocabulary via `<scope>/.canons/semantic-classes.yaml` ([`SPEC.md` §7.6](../../SPEC.md#76-scoped-semantic-class-catalogs-canonssemantic-classesyaml)) using the same YAML 1.2 `semantic-classes:` + optional `aliases:` schema (with empty, comment-only, or alias-only files valid):

1. **Downward Visibility & Sibling Isolation:** Slugs and aliases declared in `<scope>/.canons/semantic-classes.yaml` merge downward into per-scope catalog views visible to canons in `<scope>/.canons/` and descendant scopes, while remaining invisible to parent and sibling scopes. Disjoint sibling scopes may independently define the same local slug or alias with different descriptions. Embedded `standard:*` and `extended:*` canons always resolve strictly against the immutable built-in catalog alone, while root-scoped `inline:*` canons see root `.canons/semantic-classes.yaml`.
2. **Immutability & Fail-Fast Validation (Exit Code `2`):** Built-in and ancestor-scope slugs and aliases are strictly immutable; any `<scope>/.canons/semantic-classes.yaml` that shadows a built-in or ancestor slug/alias, collides a local alias with a local slug, references an unknown alias target, or violates schema/syntax rules fails fast in `discover`, `validate`, and standalone `classify` with exit code `2`.
3. **Cold-Read Scope-Aware Diagnostics:** When `validate` or standalone `classify` rejects an unknown `semantic-class:` slug that is defined in another non-visible workspace scope, it surfaces the defining `<scope>/.canons/semantic-classes.yaml` path so authors and agents immediately understand the downward-visibility boundary.
