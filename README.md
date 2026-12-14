# brain

**Agents are interchangeable. Their accumulated knowledge should not be.**

`brain` is a Rust-native, local-first, cross-agent persistent memory runtime. It gives coding and research agents — regardless of model, harness, or session — a shared, strictly scoped, provenance-tracked SQLite memory substrate accessible over CLI and MCP (stdio JSON-RPC 2.0).

## Core Properties

- **Local-first & offline by default**: Single embedded SQLite database (WAL mode, FTS5, foreign keys, `BEGIN IMMEDIATE` write transactions, versioned migrations). Zero telemetry, zero hidden network calls, zero mandatory LLM or embedding providers.
- **Typed memory ontology**: `semantic`, `episodic`, `procedural`, `decision`, `working`, `preference`, and `negative` (failed attempts / dead ends).
- **Epistemic lifecycle & provenance**: Explicit states (`proposed`, `active`, `verified`, `disputed`, `superseded`, `retracted`, `expired`), immutable revision history with optimistic concurrency control, supersession links, contradiction tracking, and heuristic confidence explicitly separated from calibrated probability.
- **Hard hierarchical scope isolation**: `Global -> Workspace -> Repository -> Branch/Worktree -> Task -> Session`, with Git-aware repository/worktree identity. Scope predicates are enforced in SQL before FTS5 ranking and double-checked in Rust.
- **Defense-in-depth security**: Deterministic pre-persistence secret redaction (PEM keys, OpenAI/Anthropic/GitHub/AWS/Stripe/Slack tokens, JWTs, Bearer headers, credentialed URLs), prompt-injection heuristic indicators, `<brain_memory_data trust="untrusted">` output framing, and strict repository-relative evidence path validation.
- **Cross-agent continuity**: First-class task checkpoints, structured agent-to-agent handoffs, bounded token-budgeted context assembly, and JSON/JSONL/Markdown export & scope-validated import.

## Workspace Architecture

```text
brain-core  ->  brain-store  ->  brain-retrieval  ->  brain-mcp / brain-cli
                                                            ^
                                                        brainbench
```

| Crate | Role |
|---|---|
| `crates/brain-core` | Pure domain ontology, scope hierarchy, state transitions, validation, secret redaction, Git project identity, config |
| `crates/brain-store` | Bundled SQLite WAL + FTS5 persistence, versioned migrations, revisions, checkpoints, handoffs, events, import/export |
| `crates/brain-retrieval` | Safe FTS5 query sanitization, hard-scoped multi-signal ranking, bounded context assembly |
| `crates/brain-mcp` | Direct stdio JSON-RPC 2.0 MCP server with 10 typed tools and 2 resources |
| `crates/brain-cli` | `brain` binary with human/JSON CLI, lifecycle event ingestion, harness config generators, and `brain mcp` |
| `benchmarks/brainbench` | Deterministic offline evaluation & latency benchmark suite |

## Quick Start

```bash
# Build release binary
cargo build --release --bin brain

# Initialize local database
./target/release/brain init

# Store a decision
./target/release/brain remember \
  --kind decision \
  --title "SQLite WAL storage" \
  --content "Use bundled SQLite with WAL mode and FTS5 for local-first persistence." \
  --importance critical

# Recall in a fresh process
./target/release/brain recall "SQLite WAL"

# Create a checkpoint and assemble bounded context for the next agent
./target/release/brain checkpoint \
  --objective "Finish storage layer" \
  --completed "Added SQLite WAL + FTS5 migrations" \
  --remaining "Wire MCP server" \
  --next-action "Run brain mcp"

./target/release/brain context --task "Continue storage layer" --budget 1500

# Run diagnostics
./target/release/brain doctor

# Run the MCP server over stdio
./target/release/brain mcp --harness codex
```

## Harness Integrations

Generate isolated configuration snippets without mutating global user configs:

```bash
brain integrations
brain connect codex
brain connect claude-code
brain connect cursor
brain connect opencode
```

| Harness | MCP Config | Lifecycle Hooks | Notes |
|---|---|---|---|
| Codex | Config generated & MCP stdio verified locally | Manual `AGENTS.md` instructions | Live Codex CLI testing pending |
| Claude Code | Config generated & MCP stdio verified locally | `SessionStart` / `Stop` hook ingestion implemented | Live Claude Code testing pending |
| Cursor | Config generated & MCP stdio verified locally | Planned | Live Cursor testing pending |
| OpenCode | Config generated & MCP stdio verified locally | Planned | Live OpenCode testing pending |
| T3 Code | Architecture proposal (`docs/integrations/t3code.md`) | Planned | No upstream fork |

## Measured Local Performance (`brainbench`)

Measured with `cargo run --release --bin brainbench` (5/5 scenarios passing, 0 scope violations, 0 stale memory exposures):

| Memories | Insert / item | Search p50 | Search p95 | Context Assembly p95 |
|---:|---:|---:|---:|---:|
| 100 | 0.17 ms | 0.21 ms | 0.27 ms | 0.85 ms |
| 1,000 | 0.20 ms | 0.62 ms | 0.75 ms | 3.17 ms |
| 10,000 | 0.23 ms | 6.55 ms | 9.86 ms | 26.28 ms |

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

- [Architecture Overview](docs/architecture/overview.md)
- [Competitive Landscape](docs/architecture/competitive-landscape.md)
- [Threat Model](docs/security/threat-model.md)
- [Security Policy](SECURITY.md)
- [ADRs](docs/adr/)
- [Integration Guides](docs/integrations/)

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
