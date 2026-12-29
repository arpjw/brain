# brain

Local-first shared memory for coding agents, implemented in Rust. `brain` exposes a stdio MCP server, CLI and embedded SDK over a single SQLite database (WAL + FTS5). It persists decisions, failed approaches, task checkpoints and recorded events across sessions and agent harnesses.

Inspired by Hatchery's [*The bitter lesson for agent memory*](https://hatchery.build/blog/the-bitter-lesson-for-agent-memory): retain evidence and let the agent decide how much detail to retrieve, instead of forcing all knowledge into an irreversible summary. `brain` combines typed, revisable memories with a queryable event log. It does not automatically import complete provider transcripts.

## Architecture

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/runtime-flow-dark.svg">
  <img src="docs/assets/runtime-flow-light.svg" width="900" alt="Agent interfaces share a local Rust runtime, which resolves scope, validates writes, and filters retrieval before ranking against one SQLite database.">
</picture>

- **Storage:** bundled SQLite with WAL, FTS5, versioned migrations and transactional memory revisions. No cloud service, model API or external database required.
- **Ingestion:** explicit MCP writes, CLI commands, structured event ingestion and optional hooks. `brain wrap` records command failures as negative knowledge and replaces them when the same command passes.
- **Retrieval:** SQL scope predicates before ranking, lexical FTS5 by default, optional local feature-hash embeddings and reciprocal rank fusion in the CLI. Context assembly includes active checkpoints and handoffs under an estimated token budget.
- **Revisions:** memories carry provenance and epistemic status. Superseded, retracted and expired entries are excluded from default retrieval without silently overwriting history. Only the CLI can mark a memory verified; agents cannot.

See [architecture](docs/architecture/overview.md) and the [Rust crates](crates/).

### Memory hierarchy

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/retrieval-flow-dark.svg">
  <img src="docs/assets/retrieval-flow-light.svg" width="900" alt="Progressive retrieval: brain_context exposes L0 and L1; brain_log_search finds L2 snippets, then a sequence-window read or scoped SQL retrieves the recorded evidence.">
</picture>

| Tier | Contents | Retrieval |
| --- | --- | --- |
| L0 — hot cache | Materialized values with source event sequences and invalidation | `brain_context`, `brain_cache` |
| L1 — index | Typed memories, checkpoints, episode summaries and event annotations | `brain_context`, `brain_recall`, `brain_sessions_list` |
| L2 — event log | Append-only normalized recorded events and an FTS5 index (subject to explicit privacy purge) | `brain_log_search`, `brain_log_read`, `brain_log_query` |

The diagram uses the synthetic pricing example in the [cross-process acceptance test](crates/brain-mcp/tests/cross_agent_acceptance.rs). Two separate MCP processes recover an architectural decision, a rejected implementation, a checkpoint and the underlying latency evidence. L2 only contains events that were explicitly ingested.

### Scope isolation

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/scope-filter-dark.svg">
  <img src="docs/assets/scope-filter-light.svg" width="900" alt="A branch in repository A may read its own scope, its repository, optional workspace and global memory; sibling branches and repository B are excluded before ranking.">
</picture>

Repository identity is derived from Git; branches and worktrees have distinct scopes. Task and session scopes can also be specified. Queries only see their own scope and authorized ancestors, not sibling repositories or branches. New memories default to the repository, so they are visible on every branch; checkpoints and handoffs stay on the active branch. This is application-level isolation, not an OS security boundary between processes running as the same user.

## Install

Build from source with Rust 1.89 or newer (recent stable recommended), or use a platform archive from [GitHub Releases](https://github.com/arpjw/brain/releases). Each release archive includes `brain`, its license and dependency notices; a separate `SHA256SUMS` download verifies the archives. Compare the downloaded archive's SHA-256 with the published checksum, extract it, and place the executable on your `PATH`.

Supported release targets: Apple Silicon macOS, x86-64 Linux, and x86-64 Windows.

The macOS binary is not signed with an Apple Developer ID or notarized, so macOS may block it when the archive was downloaded with a browser. After checking the checksum, clear the download flag on the extracted file:

```sh
xattr -d com.apple.quarantine ./brain
```

You can also allow it under System Settings > Privacy & Security, or build from source.

To build from source:

```sh
git clone https://github.com/arpjw/brain.git
cd brain
cargo install --path crates/brain-cli --locked
```

From a project you want to use with brain:

```sh
cd /path/to/project
brain init
brain doctor
```

### Connect an agent

```sh
codex mcp add brain -- "$(which brain)" mcp --harness codex
agy mcp add brain -- "$(which brain)" mcp --harness antigravity
```

Use the absolute binary path. The example is for POSIX-compatible shells; on Windows pass the full path to `brain.exe`. Registration exposes the tools but does not guarantee that a model invokes them. Add the recall/checkpoint instructions from the appropriate integration guide to your agent's instruction file.

| Harness | Integration | Verification |
| --- | --- | --- |
| Codex | [MCP + instructions](docs/integrations/codex.md) | Live verified (macOS arm64) |
| Antigravity | [MCP + instructions](docs/integrations/antigravity.md) | Live verified (macOS arm64) |
| Claude Code | [MCP + lifecycle hooks](docs/integrations/claude-code.md) | Live testing pending |
| Cursor / OpenCode | [MCP configuration](docs/integrations/cursor-opencode.md) | Protocol-level support |
| Grok Build | [MCP configuration](docs/integrations/grok-build.md) | Experimental |
| T3 Code | [Adapter proposal](docs/integrations/t3code.md) | Not implemented |

See [onboarding](docs/guides/onboarding.md) for setup, configuration and rollback.

## Usage

Record a decision and a checkpoint in one session; retrieve them from another process or agent working in the same scope.

```sh
brain remember --kind decision --title "Pricing representation" \
  "Use i64 basis points for settlement prices."

brain remember --kind negative --title "Rejected decimal path" \
  "Avoid rust_decimal in the pricing hot loop; benchmark showed a regression."

brain checkpoint --objective "Migrate pricing representation" \
  --completed "Selected i64 basis points" \
  --remaining "Implement rounding and add property tests" \
  --next-action "Define half-to-even rounding contract"

brain context --task "Continue pricing migration" --budget 1500
```

### MCP tools

| Tools | Purpose |
| --- | --- |
| `brain_remember`, `brain_revise`, `brain_forget`, `brain_history` | Create, revise, retract and inspect typed memory |
| `brain_recall`, `brain_context` | Ranked search and budgeted context assembly |
| `brain_checkpoint`, `brain_handoff` | Persist task state across agents |
| `brain_link`, `brain_conflicts`, `brain_sweep`, `brain_status` | Related memories, contradictions, retention and diagnostics |
| `brain_log_describe`, `brain_log_search`, `brain_log_read`, `brain_log_query` | Inspect recorded event schema, find and read event evidence |
| `brain_sessions_list`, `brain_cache`, `brain_event_note` | Inspect sessions, maintain hot cache and annotate events |
| `brain_blame` | Relate memory and events to a file's Git history |

See the [MCP tool schemas](crates/brain-mcp/src/schema.rs) for arguments and limits.

### Local developer tools

```sh
brain ui --port 7878       # Inspect cache, memories, conflicts and events on 127.0.0.1
brain blame src/main.rs    # Relate decisions and evidence to Git history
brain wrap -- cargo test   # Record a failing command and its recovery
brain remember --file src/main.rs "..."  # Attach a file so brain stale can track it
brain stale                # Inspect memories whose attached files changed
brain promote --branch x   # Move lasting memories from a branch to the repository
brain log describe         # Discover available event fields before querying
brain team push            # Export shareable repo-level memory to .brain/team.jsonl
brain team pull            # Import from the team file
```

Team export is opt-in; review the JSONL before committing or sharing it. Pushing merges with the existing file, and pulled memories arrive as `proposed` because anyone with commit access can edit it. The Unix daemon and [Rust SDK](crates/brain-sdk/) are available for custom integrations. [Python](sdks/python/) and [TypeScript](sdks/typescript/) clients are source previews; neither is published to a package registry.

## Evaluation

`brainbench` measures storage and retrieval correctness, scope isolation, supersession and latency. It is deterministic and offline, not an evaluation of downstream LLM task accuracy.

Recorded on macOS arm64 (Apple Silicon, Rust 1.99.0, release build before the final SQLite dependency refresh): **9/9 scenarios passed**, with zero detected scope violations or stale-memory exposures. [Raw result](benchmarks/results/v0.1.0-macos-arm64.json). Timings are machine-specific.

| Memories | Database | Insert / item | Search p50 | Search p95 | Search p99 | Context p95 |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 100 | 312 KiB | 0.16 ms | 0.15 ms | 0.20 ms | 0.31 ms | 0.64 ms |
| 1,000 | 1.57 MiB | 0.10 ms | 0.40 ms | 0.47 ms | 0.56 ms | 1.93 ms |
| 10,000 | 13.78 MiB | 0.12 ms | 2.95 ms | 3.15 ms | 3.26 ms | 14.05 ms |

```sh
cargo run --release --bin brainbench          # 100 / 1k / 10k memories
cargo run --release --bin brainbench -- --large # includes 50k
```

### Retrieval quality

Ranking is the weakest part of `brain` today. On a small, deliberately hard test, lexical, hash-embedding, hybrid and link-expanded search all returned only 1 in 6 of the relevant memories in their top five results (**Recall@5 of 0.167**).

The test has six queries, each with two relevant memories and 12 distractors that contain the exact query text, so it penalizes search that relies on matching words. Six synthetic queries are too few to predict real-world results, and the local hash embeddings are lexical features, not a learned semantic model. See the [method](benchmarks/article-evaluation/METHODOLOGY.md), [limitations](benchmarks/article-evaluation/LIMITATIONS.md) and [results](benchmarks/results/article-20261224T231309Z/SUMMARY.md).

```sh
cargo run --release --bin article_eval -- quality
```

## Security and limitations

- Default database: `~/Library/Application Support/ai.brain.brain/brain.db` (macOS) or `~/.local/share/brain/brain.db` (Linux). No telemetry or outbound network calls by default.
- Pattern-based secret redaction runs before persistence; retrieved memory is framed as untrusted data. Neither can guarantee that every secret or adversarial instruction is recognized.
- Agent-authored SQL runs in an isolated in-memory database containing scope-filtered rows, with a read-only authorizer, resource limits, and a 256 KiB result cap.
- Retraction and explicit purge remove active index entries. SQLite/WAL, backups and filesystem behavior prevent guaranteed physical disk erasure.

Read the [security policy](SECURITY.md) and [threat model](docs/security/threat-model.md) before using `brain` with sensitive project data.

## Development

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
cargo deny --locked check advisories licenses  # optional: install cargo-deny first
```

See [CONTRIBUTING.md](CONTRIBUTING.md) and the [integration guide](docs/guides/contributing-an-integration.md). Licensed under [Apache-2.0](LICENSE).
