# Deterministic Repository Sampler (`sample`)

**Status:** Authoritative Architectural Standard  
**Core Domain Engine:** Caseload Domain Engine  
**Driving Adapter:** CLI (`sample`)

---

## 1. Domain Concept & Role (`core`)

`sample` serves as the **Deterministic Repository Sampler** ([Inventory Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track)) of the Canon Clerk evaluation pipeline. Consuming the structural inventory recorded in `.census` ([`census.md`](census.md)), `sample` selects a bounded, structurally representative subset of eligible text files under explicit file-count and character-budget ceilings and records the selected files, directory coverage, and skipped-candidate provenance onto `.sample` on the cumulative `Caseload` envelope.

Because `sample` records explicit coverage ratios and stop reasons alongside every selected entry, downstream synthesis stages and coding agents operating on cold-read never conflate a bounded sample with an exhaustive repository audit.

External standards and precedents anchoring `sample`:
- **Efraimidis & Spirakis (2006)** (*Weighted Random Sampling with a Reservoir*, *Information Processing Letters* 97(5), pp. 181–185) for exact weighted sampling without replacement via exponential keys $k_f = \ln(u_f) / w_f$ (equivalently $u_f^{1 / w_f}$).
- **FIPS 180-4 (SHA-256)** for cross-platform, stable derivation of uniform variates $u_f \in (0, 1)$ from `(seed, relative_path)` without host-dependent hash randomization.
- **IEEE 754-2008** (`binary64`) paired with deterministic pure-Rust `libm` logarithm evaluation so equal-splits weights and Efraimidis–Spirakis keys remain bit-for-bit reproducible across `glibc`, `musl`, macOS, and Windows.
- **RFC 3629 (UTF-8)** for strict UTF-8 decoding, Unicode scalar character counting, and bounded byte-budget pre-checks (`chars <= bytes <= chars * 4`).
- **RFC 8259 (JSON)** for canonicalized, bit-for-bit deterministic `.sample` wire serialization.
- **POSIX.1** for normalized UTF-8 relative POSIX paths, exit code `2` usage/validation errors, graceful downstream pipe closure (`SIGPIPE`/`EPIPE` exiting `0` without diagnostic noise), and graceful `SIGINT`/`SIGTERM` termination (`130`/`143`).

### Rationale for Multi-Strategy Weighting (`blended` Default)
No single weighting lens serves every repository shape on cold-read:
- **Hierarchical Equal-Splits (`equal-splits`):** Divides weight equally at each branching directory (passing weight unchanged through unary chains like `src/main/java/com/acme/` and grouping direct leaf files into a single virtual branch alongside subdirectories). This guarantees structural breadth across distinct subsystems and prevents dense fixture folders or root dotfiles from drowning out small packages, but it can over-weight tiny 1–3 file configuration directories relative to large source trees.
- **Uniform (`uniform`):** Assigns equal weight $1 / N$ to every eligible text file, matching where the bulk of repository code resides, but can be dominated by large repetitive fixture folders.
- **Size-Weighted / Probability Proportional to Size (`size-weighted`):** Assigns weight proportional to capped file byte size (clamped to $[1,\; 4 \times \text{max\_file\_chars\_limit}]$), favoring substantive source modules over tiny stub configs while preventing giant generated blobs from distorting the weight distribution.
- **Blended (`blended`, default):** Computes the equal 1/3 convex mixture $w_f = (w_f^{\text{equal-splits}} + w_f^{\text{uniform}} + w_f^{\text{size}}) / 3$ over the three normalized weight vectors prior to a single Efraimidis–Spirakis pass, combining subsystem breadth, code-volume proportionality, and substantive-module preference while letting callers isolate any pure lens via `--sample-strategy`.

- **Imperative Verb:** `sample`
- **Court Clerkship Role:** Deterministic bounded selection and sampling provenance ([Inventory Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track)).
- **Metric Pair:** N/A (Deterministic, 100% local, 0 tokens, 0 credentials).

---

## 2. Dependencies & Prerequisites (`core`)

```mermaid
flowchart LR
    subgraph Inputs["Inputs"]
        CensusIn["Upstream .census<br/><i>(Eligible text &amp; binary inventory)</i>"]
        TargetRoot["Target Directory Tree<br/><i>(Lazy UTF-8 read verification)</i>"]
        Params["Sampling Controls<br/><i>(--sample-strategy, --sample-max-files, --sample-max-file-chars, --sample-max-total-chars, --sample-seed)</i>"]
    end

    CensusIn --> Sample["sample<br/><b>(Current Node)</b><br/><code>.sample</code>"]
    TargetRoot --> Sample
    Params --> Sample

    Sample -. "standalone CLI / cached caseload" .-> SampleReport["Sampled Manifest / JSON<br/><i>(Bounded provenance, Exit 0)</i>"]
    Sample -. "invalid flags, env, caseload, or root" .-> UsageError["Usage / Root / Caseload Error<br/><i>(Exit 2)</i>"]

    style Sample fill:#1f6feb,stroke:#58a6ff,stroke-width:2px,color:#fff
    style SampleReport stroke-dasharray: 5 5
    style UsageError stroke-dasharray: 5 5
```

- **Direct Prerequisites:** `census` ([Inventory Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track)).
- **Transitive Prerequisites:** `{census}` (independent of the other [Feeder Branches](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) and `.canon.md` rule packs).
- **Standalone Closure:** `{census, sample}` — supports naked invocation (`canon-clerk sample [path]`) without diffs, `--intent`, API credentials, or a `.canons/` directory (including empty or binary-only repositories).
- **Track Isolation:** Completely pruned from the other [Feeder Branches, Diagnostic Leaf, Adjudication Track, and Advisory Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) (see [`../scheduling.md`](../scheduling.md#2-transitive-dependency-closures--pruning)).
- **Composable Fast-Forward:** Accepts `--caseload <path|->` containing a pre-populated `.census` (skipping directory traversal and executing `sample` against `[path]`, defaulting to `.`) or a pre-populated `.sample` (fast-forwarding `.sample` unless explicit `[path]` or `--sample-*` overrides are supplied).

---

## 3. Caseload Contribution & Data Plane Constraints

### Caseload Delta
`sample` populates the `.sample` namespace on the cumulative `Caseload` envelope with the following canonicalized JSON wire fields (empty collections serialize as `[]` and are never omitted):

- **`strategy` (enum string: `"blended"` | `"equal_splits"` | `"uniform"` | `"size_weighted"`):** Effective deterministic weighting strategy (`--sample-strategy` / `CANON_CLERK_SAMPLE_STRATEGY` / single-sourced core default).
- **`seed` (string):** Effective deterministic sampling seed (`--sample-seed` / `CANON_CLERK_SAMPLE_SEED` / single-sourced core default).
- **`max_files_limit` (positive integer):** Effective selected file count cap (`--sample-max-files` / `CANON_CLERK_SAMPLE_MAX_FILES` / single-sourced core default).
- **`max_file_chars_limit` (positive integer):** Effective per-file UTF-8 character cap (`--sample-max-file-chars` / `CANON_CLERK_SAMPLE_MAX_FILE_CHARS` / single-sourced core default).
- **`max_total_chars_limit` (positive integer):** Effective aggregate character budget (`--sample-max-total-chars` / `CANON_CLERK_SAMPLE_MAX_TOTAL_CHARS` / single-sourced core default).
- **`stop_reason` (enum string: `"exhausted"` | `"max_files"` | `"max_total_chars"`):**
  - `"exhausted"`: Every readable eligible text file in `.census` was sampled without a budget cap blocking any candidate.
  - `"max_files"`: Selection stopped upon reaching `max_files_limit` with eligible candidates remaining.
  - `"max_total_chars"`: Selection stopped because the next normal-sized candidate exceeded the remaining character budget, or at least one candidate was skipped as individually `"oversized"` (`chars > min(max_file_chars_limit, max_total_chars_limit)`).
- **`census_truncated` (boolean):** Mirrors `.census.truncated` so downstream consumers know whether the upstream inventory itself hit `--census-max-files`.
- **`eligible_text_files` (non-negative integer):** Count of `"text"` entries in `.census.entries` eligible for sampling.
- **`excluded_binary_files` (non-negative integer):** Count of `"binary"` entries in `.census.entries` excluded from text sampling.
- **`sampled_files` (non-negative integer):** Count of selected files in `entries`.
- **`sampled_bytes` (non-negative integer):** Sum of `bytes` across selected `entries`.
- **`sampled_chars` (non-negative integer):** Sum of `chars` across selected `entries`.
- **`sampled_estimated_tokens` (non-negative integer):** Sum of `estimated_tokens` across selected `entries`.
- **`entries` (lexicographically sorted array by `path`):** Selected files in natural POSIX path order (matching `.census.entries`), each containing:
  - `path` (string): Normalized UTF-8 POSIX path relative to the target root.
  - `bytes` (non-negative integer): File size in bytes read from disk.
  - `chars` (non-negative integer): Exact UTF-8 Unicode scalar character count read from disk.
  - `estimated_tokens` (non-negative integer): Deterministic token estimate (`bytes / 4`, integer division, matching [`census.md`](census.md#caseload-delta)).
  - `content_class` (enum string: `"text"`): Content class of the sampled entry.
  - `file_types` (lexicographically sorted array of strings): Canonical `file-type:` slugs carried forward from `.census` (`[]` when unrecognized).
  - `weight` (floating-point number): Hierarchical Equal-Splits weight $w_f \in (0, 1]$ computed over the eligible text tree.
  - `rank` (positive integer, 1-based): Selection order in descending Efraimidis–Spirakis key rank (`1` = highest-ranked selected file).
- **`directory_coverage` (lexicographically sorted array by `directory`):** Top-level directory rollups (using `"."` for root-level files) across all directories containing eligible text files, each containing:
  - `directory` (string): Top-level directory segment name (or `"."` for files directly under the target root).
  - `eligible_text_files` (non-negative integer): Total eligible `"text"` entries under this top-level directory.
  - `sampled_files` (non-negative integer): Number of selected entries under this top-level directory.
  - `sampled_chars` (non-negative integer): Aggregate `chars` across selected entries under this top-level directory.
  - `sampled_estimated_tokens` (non-negative integer): Aggregate `estimated_tokens` across selected entries under this top-level directory.
- **`skipped_entries` (lexicographically sorted array by `path`):** Eligible candidates skipped during budget selection or lazy read verification, each containing:
  - `path` (string): Normalized UTF-8 POSIX path relative to the target root.
  - `reason` (enum string: `"oversized"` | `"permission_denied"` | `"not_found"` | `"non_utf8"` | `"io_error"`): Portable, locale-independent skip classification (raw OS `strerror` text is never serialized into `Caseload`).

### Data Plane Invariants
`sample` upholds the cross-cutting `Caseload` envelope immutability and bit-for-bit determinism contracts ([`../overview.md` §7](../overview.md#7-the-cumulative-caseload-state-container)) and Hexagonal Domain Engine isolation ([`../overview.md` §3](../overview.md#3-hexagonal-architecture-the-cli-driving-adapter-vs-core-domain-processing)), with the following `sample`-specific guarantees:
1. **Canonical Collection Ordering:** `entries`, `directory_coverage`, `skipped_entries`, and per-entry `file_types` serialize in strict lexicographical order; selection order is preserved explicitly on each entry's 1-based `rank` field.
2. **Empty & Binary-Only Hygiene:** When `.census.entries` contains zero `"text"` entries, `sample` emits a fully hydrated `.sample` payload (`entries: []`, `directory_coverage: []`, `skipped_entries: []`, `eligible_text_files: 0`, `sampled_files: 0`, `sampled_bytes: 0`, `sampled_chars: 0`, `sampled_estimated_tokens: 0`, `stop_reason: "exhausted"`) preserving `excluded_binary_files` and `census_truncated`, and exits `0`.
3. **Strictly Read-Only Posture:** `sample` never creates, modifies, or deletes files, timestamps, or scratch state inside the target workspace.
4. **Workspace-Hermetic Isolation:** The domain engine accepts `.census`, the target root path, and a narrow typed options structure explicitly and never reads environment variables or host working directories.

---

## 4. Process & Domain Logic (`core`)

1. **Eligibility Partitioning (No Redundant Traversal):**
   - Partition `.census.entries` by `content_class`: retain `"text"` entries as sampling candidates (`eligible_text_files`) and count `"binary"` entries (`excluded_binary_files`).
   - Initialize `directory_coverage` buckets for every top-level directory segment (`"."` for root-level files) present among eligible `"text"` entries.
2. **Normalized Candidate Weighting (`strategy`):**
   - Compute normalized weights summing to `1.0` over eligible `"text"` entries according to `strategy`:
     - **`equal_splits`:** Construct an in-memory directory tree over eligible `"text"` paths, starting at weight $w = 1.0$. For each directory with $S$ non-empty child subdirectories and $L$ direct eligible leaf files, split $w$ across $B = S + (1 \text{ if } L > 0 \text{ else } 0)$ branches (IEEE 754 `binary64` division), passing $w / B$ to each subdirectory and $(w / B) / L$ to each direct leaf file (unary directory chains preserve $w$ unchanged).
     - **`uniform`:** Assign $w_f = 1 / N$ to each of the $N$ eligible text files.
     - **`size_weighted`:** Clamp each entry's byte size to $[1,\; 4 \times \min(\text{max\_file\_chars\_limit}, \text{max\_total\_chars\_limit})]$ and normalize by the sum across all eligible entries.
     - **`blended` (default):** Compute the equal 1/3 convex mixture $(w_f^{\text{equal-splits}} + w_f^{\text{uniform}} + w_f^{\text{size}}) / 3$.
3. **Deterministic Efraimidis–Spirakis Key Derivation & Ranking:**
   - For each eligible candidate $f$ with weight $w_f$ and normalized POSIX `path`, compute `digest = SHA-256(seed || 0x00 || path)`.
   - Extract the first 8 bytes of `digest` as a big-endian 64-bit unsigned integer `bits`, shift right by 11 bits to obtain a 53-bit mantissa $m \in [0, 2^{53} - 1]$, and map strictly into the open unit interval $(0, 1)$ via $u_f = (m + 0.5) / 2^{53}$ (preventing $\ln(0)$ or $\ln(1) = 0$ singularities).
   - Compute $k_f = \ln(u_f) / w_f$ using deterministic IEEE 754 `binary64` natural-logarithm evaluation (strictly negative, with larger values closer to `0.0` representing higher priority).
   - Sort candidates by descending $k_f$ (IEEE 754 total ordering) with strict ascending lexicographical `path` tie-breaking.
4. **Bounded Budget Selection, Lazy Read Verification & Backfill:**
   - Let $\text{per\_file\_cap} = \min(\text{max\_file\_chars\_limit}, \text{max\_total\_chars\_limit})$. Iterate through ranked candidates while `sampled_files < max_files_limit` and `remaining_chars > 0`:
     - **Zero-Open Oversized Pre-Check:** If a candidate's byte size exceeds $4 \times \text{per\_file\_cap}$, skip immediately with reason `"oversized"` without opening the file, mark `oversized_seen`, and continue to the next candidate. If at least one file has already been selected and the candidate is guaranteed within the per-file cap ($\text{bytes} \le \text{per\_file\_cap}$) yet exceeds $4 \times \text{remaining\_chars}$, stop selection cleanly with `stop_reason = "max_total_chars"`.
     - **Bounded Read & UTF-8 Validation:** Open the candidate relative to the target root and read at most $4 \times \text{per\_file\_cap} + 1$ bytes:
       - Map OS open/read errors to portable reasons (permission denied $\to$ `"permission_denied"`, missing file $\to$ `"not_found"`, any other I/O error $\to$ `"io_error"`), emit a warning to `stderr`, record in `skipped_entries`, and backfill from the next candidate.
       - If the bounded read fills $4 \times \text{per\_file\_cap} + 1$ bytes without reaching EOF, skip with reason `"oversized"`, mark `oversized_seen`, and continue.
       - Validate strict UTF-8 (`RFC 3629`). On invalid UTF-8, emit a warning to `stderr`, record in `skipped_entries` with reason `"non_utf8"`, and backfill from the next candidate.
       - Count Unicode scalar `chars`. If `chars > per_file_cap`, skip with reason `"oversized"`, mark `oversized_seen`, and continue. If `chars > remaining_chars`, stop selection cleanly with `stop_reason = "max_total_chars"` without marking the normal-sized candidate as `"oversized"`.
     - **Accept Candidate:** Assign 1-based `rank = sampled_files + 1`, decrement `remaining_chars -= chars`, accumulate aggregate totals (`sampled_bytes`, `sampled_chars`, `sampled_estimated_tokens`), update `directory_coverage`, and append to selected `entries`.
   - **Stop Reason Classification:**
     - If `sampled_files == max_files_limit` and at least one unvisited eligible candidate remains, set `stop_reason = "max_files"`.
     - Else if `oversized_seen` is `true`, set `stop_reason = "max_total_chars"`.
     - Else set `stop_reason = "exhausted"`.
   - Sort `entries` lexicographically by `path`, `directory_coverage` lexicographically by `directory`, and `skipped_entries` lexicographically by `path`.

### Downstream Filing Feeder & Adjudication Track Handoff Contract
Downstream assessment workflows (`assess`) bridge the [Inventory Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) (`.sample.entries`) into the [Filing Feeder and the Adjudication Track](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track) without requiring full-repository eager materialization:
- `.sample.entries[].path` supplies the exact bounded target-file set (already filtered to readable UTF-8 text files within the configured character budget) as target paths for Filing Feeder target hydration and trigger matching.
- `.sample.entries[].file_types` aligns with the workspace `<scope>/.canons/file-types.yaml` catalog already resolved by `census`, avoiding divergent file-type resolution.
- `.sample` provenance (`seed`, `stop_reason`, `sampled_files`, `eligible_text_files`, `excluded_binary_files`, `directory_coverage`, `skipped_entries`, `census_truncated`) remains intact on the cumulative `Caseload` envelope so downstream generative synthesis (`assess`) explicitly qualifies findings by repository coverage.

---

## 5. Driving Adapter: CLI

```bash
# Deterministically sample the current repository (compact TSV in non-TTY / agent shells; stylish in TTY):
canon-clerk sample

# Sample a specific directory with explicit caps and seed, emitting canonicalized Caseload JSON:
canon-clerk sample ./path/to/repo --sample-max-files 40 --sample-max-total-chars 150000 --sample-seed pass-2 --json

# Pipe a pre-computed census Caseload over stdin without re-walking disk:
canon-clerk census --json | canon-clerk sample --caseload -

# Fast-forward a pre-populated .sample Caseload:
canon-clerk sample --caseload sample-caseload.json --json
```

### CLI Arguments, Flags & Environment
- `[PATH]` (optional positional operand, defaults to `.`): Target directory root used to run `census` (when not fast-forwarded) and lazily verify/read candidate files.
- `--sample-max-files <COUNT>`: Maximum selected text files (precedence: `--sample-max-files` $\succ$ `CANON_CLERK_SAMPLE_MAX_FILES` $\succ$ single-sourced core default; positive integer `>= 1`).
- `--sample-max-file-chars <COUNT>`: Maximum UTF-8 character count for any single selected file (precedence: `--sample-max-file-chars` $\succ$ `CANON_CLERK_SAMPLE_MAX_FILE_CHARS` $\succ$ single-sourced core default; positive integer `>= 1`).
- `--sample-max-total-chars <COUNT>`: Maximum aggregate UTF-8 character budget across selected files (precedence: `--sample-max-total-chars` $\succ$ `CANON_CLERK_SAMPLE_MAX_TOTAL_CHARS` $\succ$ single-sourced core default; positive integer `>= 1`).
- `--sample-strategy <blended|equal-splits|uniform|size-weighted>`: Deterministic weighting strategy (precedence: `--sample-strategy` $\succ$ `CANON_CLERK_SAMPLE_STRATEGY` $\succ$ single-sourced core default `blended`).
- `--sample-seed <SEED>`: Deterministic sampling seed string (precedence: `--sample-seed` $\succ$ `CANON_CLERK_SAMPLE_SEED` $\succ$ single-sourced core default; non-empty string).
- `--census-max-files <COUNT>`, `--census-max-depth <COUNT>`: Transitive upstream `census` bounds accepted because `census` is in `sample`'s dependency closure ([`census.md`](census.md#cli-arguments-flags--environment)).
- `--caseload <PATH|->`: Standard Caseload envelope ingestion ([`../scheduling.md`](../scheduling.md#pattern-b-composable-unix-pipelining---caseload-path-)). Fast-forwards `.census` when present (unless `[PATH]` or `--census-*` overrides are supplied) and fast-forwards `.sample` when present (unless `[PATH]`, `--census-*`, or `--sample-*` overrides are supplied).
- `--output-caseload <PATH>`: Standard cumulative `Caseload` archival ([`../overview.md`](../overview.md#the-driving-adapter-the-cli-boundary)).
- `--format <stylish|json|compact>` / `--json`: Standard output-format selection and non-interactive (`!isTTY`, `CI`, `NO_COLOR`) `compact` defaulting ([`../overview.md`](../overview.md#the-driving-adapter-the-cli-boundary)). In `stylish` mode, renders sample bounds, stop reason, directory coverage, selected entries, and skipped summary; in `compact` mode, emits a single leading `summary` line (`summary<TAB>strategy<TAB>seed<TAB>stop_reason<TAB>sampled_files/eligible_text_files<TAB>sampled_chars/max_total_chars_limit<TAB>max_file_chars_limit<TAB>sampled_estimated_tokens<TAB>excluded_binary_files<TAB>census_truncated`) ahead of `coverage` lines (`coverage<TAB>dir<TAB>sampled_files<TAB>eligible_text_files<TAB>sampled_chars<TAB>sampled_estimated_tokens`), flat `entry` lines (`entry<TAB>path<TAB>rank<TAB>bytes<TAB>chars<TAB>estimated_tokens<TAB>weight<TAB>file_types`), and `skipped` lines (`skipped<TAB>path<TAB>reason`) so cold-reading agents retain full provenance and subsystem coverage even under aggressive stdout truncation.
- `-v` / `--verbose`, `--log-file <PATH>`: Standard global logging and out-of-band JSONL telemetry ([`../overview.md`](../overview.md#8-observability--the-telemetry-event-stream)) emitting `stage: "sample"` with `total_tokens: 0`; skipped-entry warnings write strictly to `stderr`.

### Stage-Prefixed Flag Scoping
The CLI parser accepts `--sample-max-files`, `--sample-max-total-chars`, and `--sample-seed` strictly on closures containing `sample` ([Inventory Feeder](../overview.md#2-dag-topology-feeder-branches--adjudication-track--advisory-track)) and rejects them with **exit code `2`** and actionable remediation on all out-of-closure commands (see [`../scheduling.md`](../scheduling.md#pattern-c-the-stage-prefixed-flag-scoping-contract)).

### Pipeline Funnel Provenance Watermarks
- Executed with selected files: `✓ sample    : 50/623 text files (184,210 chars, 46,052 est. tokens, stop: max_files)`
- Executed with complete coverage: `✓ sample    : 18/18 text files (42,100 chars, 10,525 est. tokens, stop: exhausted)`
- Executed with zero eligible text files: `⊘ sample    : 0/0 text files sampled`
- Fast-forwarded from `--caseload`: `↷ sample    : 50/623 text files (184,210 chars, 46,052 est. tokens, fast-forward: pre-populated)`

### CLI Exit Codes
`sample` inherits the cross-cutting CLI exit code and stream-separation contracts from [`../overview.md`](../overview.md#the-driving-adapter-the-cli-boundary), with the following stage-specific outcomes:
- **0:** Successful sample (including empty or binary-only directories, skipped oversized/unreadable/non-UTF-8 candidates, and graceful downstream pipe closure on `EPIPE`/`BrokenPipe` with suppressed `stderr` diagnostics).
- **2:** Usage error, missing/non-directory/inaccessible target root, invalid or zero `--sample-max-files` / `--sample-max-total-chars` or empty `--sample-seed` (CLI or env var), rejected out-of-closure `--sample-*` flag, or malformed `--caseload` (all emitting concrete remediation guidance).
- **130 / 143:** Graceful process termination on `SIGINT` / `SIGTERM` inherited from the root CLI signal handler.
