# brain

**Agents are interchangeable. Their accumulated knowledge should not be.**

`brain` is a Rust-native, local-first, cross-agent persistent memory runtime. It gives coding and research agents — regardless of model, harness, or session — a shared, strictly scoped, provenance-tracked SQLite memory substrate accessible over CLI, MCP (stdio JSON-RPC 2.0), local Unix daemon, and Rust/Python/TypeScript SDKs.

## Core Properties

- **Local-first & offline by default**: Single embedded SQLite database (WAL mode, FTS5, foreign keys, `BEGIN IMMEDIATE` write transactions, schema v3 migrations). Zero telemetry, zero hidden network calls, zero mandatory LLM or embedding providers.
- **Typed memory ontology**: `semantic`, `episodic`, `procedural`, `decision`, `working`, `preference`, and `negative` (failed attempts / dead ends).
- **Three-tier hierarchy (L0 / L1 / L2)**:
  - **L0 (`hot_cache`)**: zero-hop materialized key/value entries with event-sequence provenance and invalidation.
  - **L1 (`session_episodes`, `event_notes`, `memories`)**: compact pointers and typed summaries injected into bounded context.
  - **L2 (`events` + `events_fts`)**: append-only log of normalized recorded events searchable via FTS5, verbatim window reads, and a bounded read-only SQL sandbox.
- **Hard hierarchical scope isolation**: `Global -> Workspace -> Repository -> Branch/Worktree -> Task -> Session`, with Git-aware repository/worktree identity. Scope predicates are enforced in SQL before ranking and re-checked in Rust.
- **Defense-in-depth security**: Deterministic pre-persistence secret redaction, prompt-injection heuristic indicators, `<brain_memory_data trust="untrusted">` output framing, strict repository-relative evidence paths, and SQLite `AuthAction` authorizer + progress/wall-time/byte limits on agent-written SQL.
- **Developer workflow tools**: `brain stale` + Git hooks (`brain hooks install`), `brain blame <file>`, `brain wrap -- <cmd>` auto-capture of failures & recoveries, `.brain/team.jsonl` sync (`brain team`), closed-loop consolidation (`brain replay`), and localhost inspector (`brain ui`).

## Workspace Architecture

| Crate / Path | Role |
|---|---|
| `crates/brain-core` | Pure domain ontology, scope hierarchy, state machine, validation, secret redaction, Git project identity |
| `crates/brain-store` | Bundled SQLite WAL + FTS5 persistence, migrations, revisions, checkpoints, handoffs, L0/L1/L2 event log, devtools |
| `crates/brain-embeddings` | Deterministic offline lexical/subword feature-hashing embedder (`local-hash-v1-d{dims}`) + SQLite vector storage |
| `crates/brain-retrieval` | Safe FTS5 search, hybrid RRF + deterministic link expansion, bounded context assembly with clamping & omission pointers |
| `crates/brain-daemon` | Optional owner-only (`0600`) Unix socket daemon with 1 MiB frame limits and 5s timeouts |
| `crates/brain-sdk` | Ergonomic Rust library facade (+ Python/TypeScript wrappers in `sdks/`) |
| `crates/brain-mcp` | Direct stdio JSON-RPC 2.0 MCP server (18 typed tools, 2 resources) |
| `crates/brain-cli` | `brain` binary: human/JSON CLI, hook ingestion, safe JSON/TOML `connect`/`disconnect`, `ui`, `wrap`, `mcp` |
| `benchmarks/brainbench` | Deterministic offline categorized evaluation & latency benchmark suite |

## Quick Start

```bash
# Install locally from source
cargo install --path crates/brain-cli --locked

# Initialize local database and verify health
brain init
brain doctor

# Store a decision (content is positional)
brain remember \
  --kind decision \
  --title "SQLite WAL storage" \
  "Use bundled SQLite with WAL mode and FTS5 for local-first persistence." \
  --importance critical

# Recall in a fresh process
brain recall "SQLite WAL"

# Create a checkpoint and assemble bounded context for the next agent
brain checkpoint \
  --objective "Finish storage layer" \
  --completed "Added SQLite WAL + FTS5 migrations" \
  --remaining "Wire MCP server" \
  --next-action "Run brain mcp"

brain context --task "Continue storage layer" --budget 1500

# Run the MCP server over stdio
brain mcp --harness codex
```

## Harness Compatibility Matrix

| Harness | Status | MCP Registration | Automatic Invocation |
|---|---|---|---|
| **Codex** (`codex-cli 0.170.0`) | **Live verified** (macOS arm64) | `codex mcp add brain -- /path/to/brain mcp --harness codex` (`~/.codex/config.toml`) | Verified via `~/.codex/AGENTS.md` (auto-called `brain_context`, `brain_remember`, `brain_checkpoint`, `brain_handoff`) |
| **Antigravity** (`agy 1.5.12`) | **Live verified** (macOS arm64) | `agy mcp add brain -- /path/to/brain mcp --harness antigravity` (`~/.gemini/config/mcp_config.json`) | Verified via `~/.gemini/GEMINI.md` (auto-recalled Codex decision, negative knowledge, checkpoint & handoff with zero manual prompt) |
| **Claude Code** | Config generated & MCP stdio verified | `brain connect claude-code` (`.mcp.json` + `.claude/settings.json` hooks) | `SessionStart` / `Stop` hook ingestion implemented; live CLI run pending |
| **Cursor / OpenCode / Grok Build** | Config generated & MCP stdio verified | `brain connect <harness>` (non-destructive JSON merge + `.brain.bak`) | Live client runs pending |
| **T3 Code** | Architecture proposal | `docs/integrations/t3code.md` | Planned |

See [Onboarding Guide](docs/guides/onboarding.md) for daily multi-project usage.

## Measured Performance (`brainbench`)

Deterministic offline retrieval/security/latency suite (`cargo run --release --bin brainbench`, Linux `x86_64` release build, **9/9 categorized scenarios passed**, **0 scope violations**, **0 stale memory exposures**; measures retrieval/storage behavior, not live LLM downstream task accuracy):

| Memories | DB Size | Insert / item | Search p50 | Search p95 | Search p99 | Context p95 |
|---:|---:|---:|---:|---:|---:|---:|
| 100 | 312 KiB | 0.33 ms | 0.20 ms | 0.37 ms | 4.74 ms | 1.88 ms |
| 1,000 | 1.60 MiB | 0.18 ms | 0.63 ms | 0.74 ms | 0.99 ms | 4.63 ms |
| 10,000 | 14.8 MiB | 0.22 ms | 7.16 ms | 7.66 ms | 8.37 ms | 30.76 ms |

## Verification

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo doc --workspace --no-deps
cargo build --release --bin brain
cargo run --release --bin brainbench
```

## Documentation

- [Onboarding Guide](docs/guides/onboarding.md)
- [Architecture Overview](docs/architecture/overview.md)
- [Bitter-Lesson Three-Tier Hierarchy](docs/architecture/bitter-lesson-hierarchy.md)
- [Phase II Hardening Tracker](docs/development/phase2-tracker.md)
- [Threat Model](docs/security/threat-model.md)
- [Security Policy](SECURITY.md)
- [Integration Guides](docs/integrations/)

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
