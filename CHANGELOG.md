# Changelog

## [0.1.0] — initial release

### Runtime
- Local SQLite WAL + FTS5 storage, typed memories with provenance, versioned migrations, revisions, supersession and conflict tracking.
- Git-aware repository, branch, worktree, task and session scopes; scoped lexical search, optional local feature hashing and hybrid rank fusion.
- Three-tier memory model: L0 materialized cache, L1 memories and episode pointers, L2 explicitly recorded normalized events with FTS5 and bounded read-only SQL.
- Structured task checkpoints, handoffs, negative knowledge, and CLI/MCP interfaces.
- Optional Unix-domain-socket daemon, local web inspector, Git staleness hooks, command wrapping, evidence-linked file history, and opt-in team JSONL export.

### Pre-release audit fixes
- Replaced the altered `LICENSE` text with the official Apache License 2.0.
- `brain connect` merges into existing files or leaves them untouched; Claude Code MCP and hook settings go to their own files.
- Memories follow a project through `git init`, its first commit and its first remote. Added `brain adopt` for other identity changes.
- MCP memories default to the repository, and the server follows branch switches. Added `brain promote` for memories left on a branch.
- Sweeps, supersession, revisions and conflicts are limited to the authorized scope. `brain sweep --all` covers the whole database.
- MCP clients can no longer mark memories verified or rewrite verified ones, and `brain team pull` imports memories as proposed.
- `brain remember --file` and the MCP `files` argument attach files, so `brain stale` works for memories saved by either.
- `brain wrap` streams output, passes stdin through, and matches recoveries to the exact command and directory.
- `brain hooks install` supports `core.hooksPath`, Husky and linked worktrees, and refuses to edit non-shell hooks.
- `brain team push` merges instead of overwriting, and `brain team pull` works from forks.
- Kind, tag, status and date filters apply before the result cap, and passed deadlines hide a memory without a sweep.
- Claude Code hooks record every turn and tool call with its session ID.
- Database files and new data directories are private to the current user, and older ones are tightened when opened.
- Removed configuration settings that had no effect; unknown keys are now an error.
- Added a CI job for the minimum supported Rust version, and corrected outdated integration statuses.

### Integrations
- Live-verified Codex and Antigravity setup on macOS arm64; other harnesses have the verification status documented in the README.
- Rust SDK plus source previews of Python and TypeScript CLI clients.

### Verification and distribution
- Cross-platform CI, cross-process acceptance tests, scoped retrieval/security regressions and reproducible offline BrainBench.
- SHA-256-checked archives for macOS arm64, Linux x86-64 and Windows x86-64, including project and dependency notices.
- Browser inspector validates local request authority and origin, requires a non-simple mutation header, bounds HTTP request heads and disallows inline event handlers.
- Dependency advisory and license-policy checks in CI; bundled SQLite upgraded to the patched 3.54.1 release. The chrono maintenance advisory is tracked in issue #7; the existing timestamp format is retained for this release.

See [README.md](README.md) for quickstart and limitations.
