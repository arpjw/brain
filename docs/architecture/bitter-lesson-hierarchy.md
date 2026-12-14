# Three-Tier Memory Hierarchy (Bitter-Lesson Architecture)

Inspired by [*The bitter lesson for agent memory*](https://hatchery.build/blog/the-bitter-lesson-for-agent-memory) (Arjun Kumar, Hatchery, Dec 2026), `brain` complements its typed memory ontology with a lossless, three-tier hierarchy over an immutable event log:

| Tier | Backing Storage | Hops | Purpose |
|---|---|---|---|
| **L0 — Hot Cache** | `hot_cache` table | **0 hops** | Frequently accessed materialized key/value views with explicit L2 `source_event_seqs` provenance and event-driven invalidation (`invalidated_by_seq`). Injected directly into `assemble_context`. |
| **L1 — High-Scent Index** | `session_episodes`, `event_notes`, `memories` | **1 hop** | Compact pointers (`session_id`, `first_seq..=last_seq`, episode summaries, task-agent event notes) that maximize information scent so agents never give up searching early. |
| **L2 — Immutable Event Log** | `events` + `events_fts` (SQLite FTS5) | **1–2 hops** | Append-only lossless source of truth. Defers compression until query time so frontier models can reconstruct exact details (e.g. mid-run schema migrations) via FTS5 snippet search, verbatim window reads, and read-only SQL. |

## Closed-Loop Agentic Retrieval Tools

Exposed identically over MCP (`brain mcp`) and CLI (`brain log` / `brain cache`):

- `brain_log_describe` / `brain log describe`: Inspect event kinds, observed JSON payload fields, sequence bounds, and sample records in scope.
- `brain_log_search` / `brain log search`: SQLite FTS5 search over `events_fts` returning ranked high-scent snippets with `seq` and `session_id`.
- `brain_log_read` / `brain log read`: Verbatim contiguous window read (`from_seq..=to_seq`) over L2 events.
- `brain_log_query` / `brain log query`: Strictly read-only SQL (`SELECT` / `WITH`) over `events`, `memories`, `sessions`, `hot_cache`, and `event_notes`.
- `brain_sessions_list` / `brain log sessions`: List past sessions with L1 episode summaries and L2 sequence bounds.
- `brain_cache` / `brain cache`: Set, list, and invalidate L0 hot cache entries with event-sequence provenance.
- `brain_event_note` / `brain log note|notes`: Attach and query L1 notes on immutable L2 event sequences.

## Security Boundary for Agent-Written SQL (`brain_log_query`)

`query_events_readonly` never executes agent-supplied SQL against the primary SQLite database:
1. Validates the query is a single `SELECT` or `WITH` statement with no write/DDL/PRAGMA keywords or multi-statement semicolons.
2. Populates an **ephemeral isolated in-memory SQLite database** containing *only* rows authorized by `authorized_scope.authorized_read_keys()`.
3. Locks the sandbox with `PRAGMA query_only = ON;` and caps returned rows at 200.

This makes both cross-scope data leakage and database mutation mathematically impossible even under arbitrary adversarial SQL inputs.
