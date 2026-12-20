# Triangular Git Worktrees

Canon Clerk recommends a **bare clone + Git worktrees** layout paired with a **triangular Git remote topology** so contributors and AI coding assistants can work on multiple issues in parallel without stashing, switching branches, or duplicating Git object stores.

## Bare Clone + Worktrees vs. Traditional Clones

A traditional `git clone` maintains a single working directory per repository. Working on multiple pull requests or delegating parallel tasks to AI assistants requires repeatedly stashing work, switching branches, or maintaining redundant full clones.

With a bare repository (`.bare/`) and sibling worktrees, every active branch gets its own isolated working directory while sharing one local Git object database:

```text
canon-clerk/                      # Workspace super-root (container folder)
├── .bare/                        # Bare Git repository (database, objects, refs)
├── .git                          # Pointer file: "gitdir: ./.bare"
├── AGENTS.md                     # Symlink: ./main/AGENTS.md
├── .agents/                      # Symlink: ./main/.agents
├── main/                         # Dedicated worktree tracking upstream/main
└── <issue-number>-<slug>/        # Isolated worktrees for feature branches
```

Because `main` remains checked out in its own dedicated directory (`main/`), feature worktrees never check out `main` directly—avoiding branch-lock collisions while keeping `main/` available as a clean read-only reference.

## Triangular Remote Topology

In a triangular workflow, reads and writes follow three distinct legs across two remotes:

- **`upstream`** (`PAIR-code/canon-clerk`): Canonical repository from which updates are fetched (`upstream/main`).
- **`origin`** (`<your-username>/canon-clerk`): Personal fork to which feature branches are pushed (`origin/<branch>`).
- **Pull requests**: Opened from `origin:<branch>` into `upstream:main`.

Local `main` tracks `upstream/main` strictly via fast-forward merges and never accumulates unmerged feature commits.

## Related Guides

- [Development Setup](development-setup.md) — One-time machine and bare-worktree setup commands.
- [Development Workflow](development-workflow.md) — Day-to-day worktree scaffolding, syncing, and post-merge teardown.
