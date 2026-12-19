# Changelog

## [0.1.0] — initial release

### Runtime
- Local SQLite WAL + FTS5 storage, typed memories with provenance, versioned migrations, revisions, supersession and conflict tracking.
- Git-aware repository, branch, worktree, task and session scopes; scoped lexical search, optional local feature hashing and hybrid rank fusion.
- Three-tier memory model: L0 materialized cache, L1 memories and episode pointers, L2 explicitly recorded normalized events with FTS5 and bounded read-only SQL.
- Structured task checkpoints, handoffs, negative knowledge, and CLI/MCP interfaces.
- Optional Unix-domain-socket daemon, local web inspector, Git staleness hooks, command wrapping, evidence-linked file history, and opt-in team JSONL export.

### Integrations
- Live-verified Codex and Antigravity setup on macOS arm64; other harnesses have the verification status documented in the README.
- Rust SDK plus source previews of Python and TypeScript CLI clients.

### Verification and distribution
- Cross-platform CI, cross-process acceptance tests, scoped retrieval/security regressions and reproducible offline BrainBench.
- SHA-256-checked archives for macOS arm64, Linux x86-64 and Windows x86-64, including project and dependency notices.
- Browser inspector validates local request authority and origin, requires a non-simple mutation header, bounds HTTP request heads and disallows inline event handlers.
- Dependency advisory and license-policy checks in CI; bundled SQLite upgraded to the patched 3.54.1 release. The chrono maintenance advisory is tracked in issue #7; the existing timestamp format is retained for this release.

See [README.md](README.md) for quickstart and limitations.
