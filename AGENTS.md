# AGENTS.md

Welcome! This document provides orientation, architectural anchors, and operational guidelines for AI coding assistants (such as Antigravity, Cursor, Claude Code, and Copilot) working in the **Canon Clerk** repository.

## 1. Project Overview

**Canon Clerk** is an automated review gate that enforces _canons_—standard engineering rule packs and repository-specific invariants authored as Markdown files (with optional YAML frontmatter). Evaluation is orchestrated across the **Caseload DAG** (Filing Feeder `intake` → `discover` → `validate`, Environment Feeder `configure`, Survey Feeder `survey`, and Inventory Feeder `census` → `sample`; converging into the Adjudication Track `classify` → `docket` → `admit` → `dismiss` → `vet` → `trial` → `audit` and Advisory Track `screen` → `apprise` → `advise`, with diagnostic `probe`). See [SPEC.md](SPEC.md) for the formal canon specification and [docs/architecture.md](docs/architecture.md) (with [overview](docs/architecture/overview.md)) for the Caseload pipeline architecture.

> **Canon:** *(n)*. A source code or repository change rule that is: **semantic**, **atomic**, **falsifiable**, **bounded**, **grounded**, **salient**, and **correctable**.

**Design Philosophy (AI-Ergonomics First):** The primary users and beneficiaries of `canon-clerk` are AI coding agents running on frontier models. Accordingly, **AI-ergonomics—especially on cold-read—are a first-class design concern**: when weighing design, CLI, schema, output, or documentation trade-offs, favor clarity, self-describing surfaces, and unambiguous defaults for an agent encountering the tool or codebase for the first time.

**Primary Repository:** `PAIR-code/canon-clerk`

## 2. Workspace Orientation: Super-Root vs. Worktree Checkout

Canon Clerk uses a **triangular Git worktree layout**. Depending on how the workspace was opened, your current working directory may be at one of two distinct levels:

### Level A: The Workspace Container (Super-Root)
- **Characteristics:** Contains `.bare/` (bare Git directory), a root `.git` pointer file (`gitdir: ./.bare`), root symlinks (`AGENTS.md -> ./main/AGENTS.md`, `.agents/ -> ./main/.agents`), and sibling directories like `main/` and `<issue-number>-<slug>/`.
- **CRITICAL DIRECTIVE FOR AGENTS:**
  - **Do NOT** execute builds, tests, or code edits directly in the container super-root.
  - **Always navigate into a worktree directory** before executing development tasks (e.g. `cd main` or `cd <issue-number>-<slug>`).
  - When starting work on an issue, scaffold a new worktree using the `git-worktree` skill. 

### Level B: A Worktree Checkout (Repo Root)
- **Characteristics:** Contains `.canons/`, `docs/`, `README.md`, and project files directly in `.`.
- **DIRECTIVES FOR AGENTS:**
  - You are inside an active working branch. Proceed normally with code editing, testing, and Git operations.
  - **Doc-Driven Architecture (DDA):** Canon Clerk follows a Doc-Driven engineering workflow. The living system architecture in `docs/architecture/` (and `SPEC.md`) is the authoritative source of truth. When planning or introducing substantive changes:
    1. Update the authoritative contracts in `docs/architecture/` first.
    2. Inspect the spec diff against `upstream/main` to identify affected components and contracts.
    3. Draft an implementation plan and execute code changes matching the updated architecture.
    4. Verify compliance via tests and typechecks before committing.
