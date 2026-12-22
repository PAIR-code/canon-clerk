# Repository Inventory Census (`census`)

**Status:** Authoritative Architectural Standard  
**Core Domain Engine:** Caseload Domain Engine  
**Driving Adapter:** CLI (`census`)

---

## 1. Domain Concept & Role (`core`)

`census` serves as the **Repository Inventory Cataloger** (Branch D: Repository Inventory Track) of the Canon Clerk evaluation pipeline. It deterministically traverses a target directory tree and records a factual, workspace-hermetic structural inventory—file entries, byte and estimated-token sizes, content classifications, file-type tags, top-level directory rollups, and inaccessible-entry provenance—onto `.census` on the cumulative `Caseload` envelope.

`census` describes the workspace without prohibiting tracked assets: tracked binary files and assets remain inventoried rather than silently dropped, enabling downstream stages and coding agents on cold-read to inspect repository shape before spending model tokens or configuring API credentials.

External standards and precedents anchoring `census`:
- **Git `.gitignore` & `.git/info/exclude` semantics** (via in-process traversal with zero `git` subprocesses) for nested ignore rules and negation (`!`).
- **POSIX.1** for normalized UTF-8 relative POSIX paths, non-following symlink containment (`follow_links(false)`), exit code `2` usage/validation errors, and graceful `SIGINT`/`SIGTERM` termination (`130`/`143`).
- **Git `buffer_is_binary` / `pre-commit` `identify` / RFC 3629 (UTF-8)** for selective 8 KiB prefix sniffing (`text` | `binary`) and UNIX `#!` shebang interpreter extraction on ambiguous files.
- **GitHub Linguist / `pre-commit` `identify` composable `file-type:` classification** and **YAML 1.2** for built-in and workspace-scoped `<scope>/.canons/file-types.yaml` catalog overlays (see [`../policy.md`](../policy.md#6-declarative-built-in-file-type-catalog--role-traits)).
- **RFC 8259 (JSON)** for canonicalized, bit-for-bit deterministic `.census` wire serialization.

- **Imperative Verb:** `census`
- **Court Clerkship Role:** Deterministic repository inventory and structural reconnaissance (Branch D).
- **Metric Pair:** N/A (Deterministic, 100% local, 0 tokens, 0 credentials).

---

## 2. Dependencies & Prerequisites (`core`)

```mermaid
flowchart LR
    subgraph Inputs["Inputs"]
        TargetRoot["Target Directory Tree<br/><i>(Files, .gitignore, .git/info/exclude, &amp; &lt;scope&gt;/.canons/file-types.yaml)</i>"]
        Params["Runtime Bounds<br/><i>(--census-max-files, --census-max-depth)</i>"]
    end

    TargetRoot --> Census["census<br/><b>(Current Node)</b><br/><code>.census</code>"]
    Params --> Census

    Census -. "standalone CLI / cached caseload" .-> CensusReport["Census Inventory / JSON<br/><i>(Deterministic inventory, Exit 0)</i>"]
    Census -. "missing/inaccessible root or invalid config" .-> UsageError["Usage / Root / Catalog Error<br/><i>(Exit 2)</i>"]

    style Census fill:#1f6feb,stroke:#58a6ff,stroke-width:2px,color:#fff
    style CensusReport stroke-dasharray: 5 5
    style UsageError stroke-dasharray: 5 5
```

- **Direct Prerequisites:** None (Root node of Branch D: Repository Inventory Track).
- **Transitive Prerequisites:** None (Independent of `intake`, `.canon.md` rule packs, `discover`, `validate`, `configure`, and `survey`).
- **Standalone Closure:** `{census}` — supports naked invocation (`canon-clerk census [path]`) without diffs, `--intent`, API credentials, or a `.canons/` directory (including empty directories and non-git tarball extracts).
- **Track Isolation:** Completely pruned from the other [Feeder Branches, Diagnostic Leaf, Adjudication Track, and Advisory Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track).
- **Reusable Across Invocations:** Because a repository inventory is purely deterministic for a given directory state, `canon-clerk census --json` or `--output-caseload` can be cached once and supplied to subsequent runs via `--caseload`.

---

## 3. Caseload Contribution & Data Plane Constraints

### Caseload Delta
`census` populates the `.census` namespace on the cumulative `Caseload` envelope with the following canonicalized JSON wire fields (empty collections serialize as `[]` and are never omitted):

- **`file_type_files` (lexicographically sorted array of strings):** Workspace-relative POSIX paths of direct `<scope>/.canons/file-types.yaml` catalog files discovered and merged onto the built-in `FileTypeCatalog` (`[]` when none exist).
- **`fallback_prune_applied` (boolean):** `true` when no root `.gitignore` existed in the target directory and the deterministic fallback prune list was active; `false` otherwise.
- **`max_files_limit` (positive integer):** Effective total entry count cap applied during traversal (`--census-max-files` / `CANON_CLERK_CENSUS_MAX_FILES` / core default).
- **`max_depth_limit` (optional positive integer, omitted when unbounded):** Effective traversal depth limit when configured via `--census-max-depth` / `CANON_CLERK_CENSUS_MAX_DEPTH`.
- **`truncated` (boolean):** `true` when traversal stopped early upon reaching `max_files_limit` in canonical order; `false` otherwise.
- **`total_files` (non-negative integer):** Count of inventoried entries in `entries`.
- **`total_bytes` (non-negative integer):** Sum of `bytes` across all entries in `entries`.
- **`total_estimated_tokens` (non-negative integer):** Sum of `estimated_tokens` across all entries in `entries`.
- **`entries` (lexicographically sorted array by `path`):** Flat factual inventory records, each containing:
  - `path` (string): Normalized UTF-8 POSIX path relative to the target root.
  - `bytes` (non-negative integer): File size in bytes from filesystem metadata.
  - `estimated_tokens` (non-negative integer): Deterministic token estimate computed as `bytes / 4` (integer division).
  - `content_class` (enum string: `"text"` | `"binary"`): Classification inferred zero-open for known extensions/basenames or via selective 8 KiB prefix peek for ambiguous files.
  - `file_types` (lexicographically sorted array of strings): Canonical `file-type:` slugs matched for this entry (`[]` when unrecognized).
  - `shebang` (optional string, omitted when absent): Extracted `#!` interpreter basename when an ambiguous text file begins with a shebang line.
- **`directory_rollups` (lexicographically sorted array by `directory`):** Top-level directory summaries (using `"."` for root-level files) for cold-read repository scouting, each containing:
  - `directory` (string): Top-level directory segment name (or `"."` for files directly under the target root).
  - `file_count` (non-negative integer): Number of inventoried entries under this top-level directory.
  - `total_bytes` (non-negative integer): Aggregate `bytes` across entries in this rollup.
  - `estimated_tokens` (non-negative integer): Aggregate `estimated_tokens` across entries in this rollup.
  - `file_type_counts` (lexicographically ordered object mapping canonical `file-type:` slug to positive integer count): Distribution of matched file types within this rollup.
- **`inaccessible_entries` (lexicographically sorted array by `path`):** Interior entries skipped due to filesystem access or symlink errors, each containing:
  - `path` (string): Normalized UTF-8 POSIX path relative to the target root.
  - `entry_kind` (enum string: `"file"` | `"directory"` | `"symlink"` | `"unknown"`): Kind of skipped filesystem entry.
  - `reason` (enum string: `"permission_denied"` | `"broken_symlink"` | `"io_error"`): Portable, locale-independent classification (raw OS `strerror` text is never serialized into `Caseload`).

### Data Plane Invariants
`census` upholds the cross-cutting `Caseload` envelope immutability and bit-for-bit determinism contracts ([`../overview.md` §7](../overview.md#7-the-cumulative-caseload-state-container)) and Hexagonal Domain Engine isolation ([`../overview.md` §3](../overview.md#3-hexagonal-architecture-the-cli-driving-adapter-vs-core-domain-processing)), with the following `census`-specific guarantees:
1. **Canonical Collection Ordering:** `entries`, `directory_rollups`, `inaccessible_entries`, `file_type_files`, per-entry `file_types`, and `file_type_counts` serialize in strict lexicographical order, with no wall-time cutoffs or locale-dependent OS error strings.
2. **Empty Directory Hygiene:** When the target directory is empty (or contains only ignored files), `census` emits a fully hydrated `.census` payload (`entries: []`, `directory_rollups: []`, `inaccessible_entries: []`, `total_files: 0`, `total_bytes: 0`, `total_estimated_tokens: 0`, `truncated: false`) and exits `0`.
3. **Strictly Read-Only Posture:** `census` never creates, modifies, or deletes files, timestamps, or scratch state inside the target workspace.
4. **Workspace-Hermetic Isolation:** The domain engine accepts the target root path and a narrow typed options structure explicitly and never reads environment variables, process working directory, or user home directories (`~/.gitconfig`, `$XDG_CONFIG_HOME`).

---

## 4. Process & Domain Logic (`core`)

1. **Target Root Validation (Fail-Fast Exit `2`):**
   - Verify the target root exists, is a readable directory, and can be opened for directory iteration before walking. Missing, non-directory, or unreadable target roots fail fast with **exit code `2`** and a concrete remediation hint.
2. **Workspace-Hermetic `.gitignore`-Aware Traversal:**
   - Walk the target directory in-process (zero `git` subprocesses) in canonical lexicographical filename order (`sort_by_file_name`).
   - Enable nested `.gitignore` (including `!` negation) and repo-local `.git/info/exclude` with `git_ignore(true)`, `git_exclude(true)`, and `require_git(false)` so non-git directories and tarball extracts honor `.gitignore`.
   - Disable workspace-piercing and non-standard ignore sources: `git_global(false)`, `parents(false)`, `ignore(false)`, and `follow_links(false)`.
   - Set `hidden(false)` with explicit `.git/` exclusion so dotfiles and dot-directories (`.github/`, `.canons/`, `.eslintrc`, etc.) remain visible.
   - **Root-Absent Fallback Pruning:** When no root `.gitignore` file exists in the target directory, record `fallback_prune_applied: true` and apply a deterministic fallback prune list: prune `node_modules/`, `.venv/`, and `__pycache__/` at any depth, and root-anchor `/target/`, `/dist/`, and `/build/` so legitimate nested source directories (such as `src/target/` or `pkg/build/`) are never silently hidden.
   - **Bounds Enforcement:** Apply optional `max_depth_limit` when configured. Stop cleanly upon reaching `max_files_limit` inventoried files in canonical traversal order and set `truncated: true`.
3. **Scoped `<scope>/.canons/file-types.yaml` Resolution (Fail-Fast Exit `2`):**
   - Discover and compile workspace-scoped `<scope>/.canons/file-types.yaml` overlays downward onto the built-in `FileTypeCatalog` via the shared workspace policy engine ([`../policy.md`](../policy.md#6-declarative-built-in-file-type-catalog--role-traits)).
   - Emit non-fatal warnings to `stderr` for ignored nested `file-types.yaml` files inside `.canons/` subdirectories, and fail fast with **exit code `2`** on malformed YAML, schema errors, shadowing, cycles, or path traversal.
   - Record discovered direct `<scope>/.canons/file-types.yaml` paths in `.census.file_type_files`.
4. **Zero-Open Classification & Selective 8 KiB Peeking:**
   - For each regular file entry, evaluate static path/extension/basename rules against the entry's scope-resolved `FileTypeCatalog` with **zero extra file opens**.
   - Files whose extension or basename maps to a known static file type are classified without opening the file (recording `file_types` and deterministic `content_class`: `"binary"` for known binary asset types, `"text"` for known text/source/config types).
   - **Ambiguous files** (extensionless files and unrecognized extensions) undergo a single bounded 8 KiB prefix peek using the shared byte sniffer and `#!` shebang extractor ([`SPEC.md` §4.2.3](../../../SPEC.md#42-deterministic-derivation-rules)) to determine `content_class` (`"text"` | `"binary"`), optional `shebang`, and any shebang-derived `file_types`.
   - If an ambiguous file's 8 KiB peek fails with `EACCES`/`EPERM` or another I/O error, omit it from `entries`, record it in `inaccessible_entries` with normalized `reason`, and emit a diagnostic warning on `stderr`.
5. **Interior Inaccessible Entries & Broken Symlinks:**
   - When traversal encounters an inaccessible interior directory or file (`EACCES`, `EPERM`), a broken symlink, or an interior I/O error, skip the entry, continue walking remaining siblings, record the skipped entry in `inaccessible_entries`, emit a diagnostic warning on `stderr`, and exit `0`.
6. **Top-Level Directory Rollups:**
   - Aggregate `entries` by top-level directory segment (`"."` for root-level files) into `directory_rollups`, summing `file_count`, `total_bytes`, `estimated_tokens`, and per-slug `file_type_counts` in canonical lexicographical order.

---

## 5. Driving Adapter: CLI

```bash
# Scout the current repository (compact TSV in non-TTY / agent shells; stylish in TTY):
canon-clerk census

# Scout a specific directory and emit canonicalized Caseload JSON:
canon-clerk census ./path/to/repo --json

# Cap traversal depth and entry count and archive the Caseload:
canon-clerk census --census-max-depth 4 --census-max-files 5000 --output-caseload census-caseload.json

# Fast-forward a pre-populated .census caseload without re-walking disk:
canon-clerk census --caseload census-caseload.json --json
```

### CLI Arguments, Flags & Environment
- `[PATH]` (optional positional operand, defaults to `.`): Target directory to inventory.
- `--census-max-files <COUNT>`: Deterministic cap on inventoried file entries (precedence: `--census-max-files` $\succ$ `CANON_CLERK_CENSUS_MAX_FILES` $\succ$ single-sourced core default; positive integer `>= 1`).
- `--census-max-depth <COUNT>`: Optional maximum directory traversal depth (precedence: `--census-max-depth` $\succ$ `CANON_CLERK_CENSUS_MAX_DEPTH` $\succ$ unbounded; positive integer `>= 1`).
- `--caseload <PATH|->`: Standard Caseload envelope ingestion ([`../scheduling.md`](../scheduling.md#pattern-b-composable-unix-pipelining---caseload-path-)). Fast-forwards pre-populated `.census` without walking disk unless explicit `[PATH]`, `--census-max-files`, or `--census-max-depth` overrides are passed.
- `--output-caseload <PATH>`: Standard cumulative `Caseload` archival ([`../overview.md`](../overview.md#the-driving-adapter-the-cli-boundary)).
- `--format <stylish|json|compact>` / `--json`: Selects cumulative `Caseload` JSON (`--json` / `--format json`), human-readable `stylish` summary, or tab-separated `compact` records. When omitted, defaults to unadorned `compact` in non-interactive environments (`!isTTY`, `CI`, or `NO_COLOR`) and `stylish` in interactive TTY sessions.
- `-v` / `--verbose`, `--log-file <PATH>`: Standard global logging and out-of-band JSONL telemetry ([`../overview.md`](../overview.md#8-observability--the-telemetry-event-stream)) emitting `stage: "census"` with `total_tokens: 0`; skipped-entry warnings write strictly to `stderr`.

### Stage-Prefixed Flag Scoping
`--census-max-files` and `--census-max-depth` are accepted strictly on closures containing `census` (Branch D) and rejected with **exit code `2`** on all out-of-closure commands (see [`../scheduling.md`](../scheduling.md#pattern-c-the-stage-prefixed-flag-scoping-contract)).

### Pipeline Funnel Provenance Watermarks
- Executed with inventoried files: `✓ census    : 142 files (48,210 est. tokens across 6 top-level dirs)`
- Executed with truncated cap: `✓ census    : 5,000 files (truncated at --census-max-files 5,000)`
- Executed on empty directory: `⊘ census    : 0 files inventoried`
- Fast-forwarded from `--caseload`: `↷ census    : 142 files (fast-forward: pre-populated)`

### CLI Exit Codes
- **0:** Successful census (including empty directories, truncated runs, and skipped interior inaccessible entries).
- **2:** Usage error, missing/non-directory/inaccessible target root (with concrete remediation hint), malformed `<scope>/.canons/file-types.yaml`, invalid or zero `--census-max-files` / `--census-max-depth` value (CLI or env var), rejected out-of-closure `--census-*` flag, or malformed `--caseload`.
- **130 / 143:** Graceful process termination on `SIGINT` / `SIGTERM` inherited from the root CLI signal handler.
