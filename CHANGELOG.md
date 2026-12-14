# Changelog

All notable changes to `brain` are documented in this file.

## [0.1.0] - 2026-12-13

### Added
- **Workspace crates**: `brain-core`, `brain-store`, `brain-embeddings`, `brain-retrieval`, `brain-daemon`, `brain-sdk`, `brain-mcp`, `brain-cli`, and `brainbench`.
- **Storage & hardening**: SQLite WAL + FTS5 schema v2 (`access_count`, `last_accessed_at`, `memory_embeddings`, `memory_links`), retry-safe multi-process WAL initialization, retention/TTL sweep (`brain sweep`), contradiction candidate detection + scoped conflict resolution/dismissal, `brain doctor --repair`, `brain config`, and `--force` safeguard on physical `--purge`.
- **Stage 2 & 3 retrieval**: zero-network local deterministic embeddings (`LocalHashEmbedder`), pluggable `Embedder` trait, SQLite vector persistence, Reciprocal Rank Fusion (`--hybrid`), decision/entity link traversal (`brain link`, `--expand-links`), file-path/access-frequency Stage 3 ranking boosts, and non-destructive consolidation analysis (`brain consolidate`).
- **Daemon, SDKs, integrations & packaging**: local Unix-domain-socket JSON-RPC daemon (`brain daemon start/stop/status/ping`, mode `0o600` socket), Rust SDK (`brain-sdk`), zero-dependency Python (`sdks/python`) and TypeScript (`sdks/typescript`) clients, shell completions (`brain completions`), Grok Build / Antigravity / T3 Code sidecar config generators, release workflow (`.github/workflows/release.yml`), and Homebrew formula (`packaging/homebrew/brain.rb`).
- **Verification & BrainBench**: 29 passing tests (unit, proptest, multi-process OS contention, migration safety, daemon IPC, SDK, MCP E2E, CLI E2E) and 8/8 passing BrainBench scenarios including 9.6x token-efficiency baseline and multi-hop hybrid decision chains.
- Typed, versioned memory ontology (`semantic`, `episodic`, `procedural`, `decision`, `working`, `preference`, `negative`) with epistemic status state machine and provenance/evidence references.
- Hierarchical scope isolation (`global`, `workspace`, `repository`, `branch`, `worktree`, `task`, `session`) and Git-aware project identity.
- Deterministic pre-persistence secret redaction and heuristic prompt-injection indicator detection.
- Bundled SQLite storage engine with WAL mode, versioned migrations, optimistic revision concurrency, supersession/conflict tracking, FTS5 full-text indexing, checkpoints, handoffs, idempotent event ingestion, and JSON/JSONL/Markdown export & validated import.
- Hard-scoped lexical retrieval with multi-signal ranking and budgeted context assembly with untrusted-data framing.
- Standards-compliant MCP stdio server (`brain_remember`, `brain_recall`, `brain_context`, `brain_checkpoint`, `brain_handoff`, `brain_revise`, `brain_forget`, `brain_history`, `brain_conflicts`, `brain_status` + resources).
- CLI with `init`, `status`, `doctor`, `remember`, `recall`, `search`, `context`, `checkpoint`, `handoff`, `history`, `revise`, `conflicts`, `forget`, `export`, `import`, `ingest`, `connect`, `disconnect`, `integrations`, and `mcp`.
- Verified configuration generators and documentation for Codex, Claude Code (MCP + lifecycle hooks), Cursor, OpenCode, and T3 Code research/proposal.
- Deterministic `brainbench` evaluation and performance benchmark suite.
