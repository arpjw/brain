# Changelog

All notable changes to `brain` are documented in this file.

## [0.1.0] - 2026-12-13

### Added
- Initial Rust workspace (`brain-core`, `brain-store`, `brain-retrieval`, `brain-mcp`, `brain-cli`, `brainbench`).
- Typed, versioned memory ontology (`semantic`, `episodic`, `procedural`, `decision`, `working`, `preference`, `negative`) with epistemic status state machine and provenance/evidence references.
- Hierarchical scope isolation (`global`, `workspace`, `repository`, `branch`, `worktree`, `task`, `session`) and Git-aware project identity.
- Deterministic pre-persistence secret redaction and heuristic prompt-injection indicator detection.
- Bundled SQLite storage engine with WAL mode, versioned migrations, optimistic revision concurrency, supersession/conflict tracking, FTS5 full-text indexing, checkpoints, handoffs, idempotent event ingestion, and JSON/JSONL/Markdown export & validated import.
- Hard-scoped lexical retrieval with multi-signal ranking and budgeted context assembly with untrusted-data framing.
- Standards-compliant MCP stdio server (`brain_remember`, `brain_recall`, `brain_context`, `brain_checkpoint`, `brain_handoff`, `brain_revise`, `brain_forget`, `brain_history`, `brain_conflicts`, `brain_status` + resources).
- CLI with `init`, `status`, `doctor`, `remember`, `recall`, `search`, `context`, `checkpoint`, `handoff`, `history`, `revise`, `conflicts`, `forget`, `export`, `import`, `ingest`, `connect`, `disconnect`, `integrations`, and `mcp`.
- Verified configuration generators and documentation for Codex, Claude Code (MCP + lifecycle hooks), Cursor, OpenCode, and T3 Code research/proposal.
- Deterministic `brainbench` evaluation and performance benchmark suite.
