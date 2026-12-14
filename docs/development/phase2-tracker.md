# Phase II Hardening & Verification Tracker

Baseline recorded on `2026-12-13` against commit `2e6ce52` (`rustc 1.100.1`, Linux `x86_64`, 8 vCPUs).

## Environment & Live Harness Availability

| Check | Result |
|---|---|
| `cargo fmt --all -- --check` | Pass |
| `cargo clippy --workspace --all-targets -- -D warnings` | Pass (0 warnings) |
| `cargo test --workspace` | Pass (38/38 after Phase II additions) |
| `cargo doc --workspace --no-deps` | Pass (0 warnings) |
| `cargo build --release --bin brain` | Pass |
| `cargo run --release --bin brainbench` | Pass (9/9 categorized scenarios, 0 scope violations, 0 stale exposures) |
| Live harness binaries (`codex`, `claude`, `opencode`, `cursor`, `antigravity`, `grok`, `t3code`) | **None installed on this VM** — live harness validation remains blocked on this VM; protocol-level cross-process MCP E2E and config merge/disconnect are verified. |

## Prioritized Findings (P0–P2)

### P0 — Security & Correctness Blockers (All Resolved)

| ID | Area | Finding | Status |
|---|---|---|---|
| **P0-1** | `brain-store/src/event_log.rs` | Agent-written SQL had no SQLite authorizer, progress handler, wall-time cutoff, expression/allocation limits, or output byte cap — vulnerable to recursive CTE / `zeroblob` DoS. | **Fixed & tested** (`rusqlite` `limits`+`hooks`, `AuthAction` authorizer, 500-tick / 250 ms progress handler, 256 KiB output / 16 KiB cell caps, adversarial tests in `bitter_lesson_tests.rs`). |
| **P0-2** | `brain-store/src/store.rs`, `event_log.rs` | `forget_memory` / `revise_memory` left stale `memory_embeddings` rows; no scoped event privacy purge cascading to `events_fts`, `event_notes`, and `hot_cache`. | **Fixed & tested** (embeddings cleared on revise/forget; added `purge_event_scoped` + secret redaction & cascade regression test). |
| **P0-3** | `brain-daemon/src/lib.rs` | Unix daemon used unbounded `read_line` with no read/write timeouts. | **Fixed & tested** (1 MiB bounded frame reader, 5s socket read/write timeouts, JSON-RPC `-32600` on oversize frame). |

### P1 — High-Priority Reliability & DX Issues (All Resolved)

| ID | Area | Finding | Status |
|---|---|---|---|
| **P1-1** | `brain-embeddings/src/lib.rs` | `LocalHashEmbedder::model_id()` returned `"local-hash-v1"` without dimensionality. | **Fixed & tested** (`local-hash-v1-d{dims}`, deterministic `MemoryId` tie-breaking, honest lexical-hash doc comment). |
| **P1-2** | `brain-store/src/store.rs` | `revise_memory` did not invalidate stale `memory_embeddings`. | **Fixed** (deleted inside revision transaction). |
| **P1-3** | `brain-retrieval/src/hybrid.rs` | Link expansion iterated `HashMap::keys().take(5)` nondeterministically without neighbor cap. | **Fixed** (deterministic `(score desc, id asc)` seed sort, `visited` cycle set, `MAX_LINK_NEIGHBORS = 20`). |
| **P1-4** | `brain-retrieval/src/context.rs` | Oversized single memories could be silently dropped with no omitted-memory pointer. | **Fixed** (600-byte char-boundary clamping + `Omitted due to token budget: N` pointer). |
| **P1-5** | `brain-cli/src/integrations.rs` | `write_config_file` overwrote existing configs; `disconnect_json_config` did not support TOML or backups. | **Fixed & tested** (non-destructive JSON & Codex TOML merge, `.brain.bak` backups, JSON+TOML disconnect). |
| **P1-6** | `brain-store/src/store.rs` | `ingest_event` inserted into `events` and `events_fts` in separate statements. | **Fixed** (single `BEGIN IMMEDIATE` transaction). |

### P2 — Evaluation, Acceptance & Documentation (All Resolved Except Live VM Harnesses)

| ID | Area | Finding | Status |
|---|---|---|---|
| **P2-1** | `brain-mcp/tests/cross_agent_acceptance.rs` | Needed realistic two-agent cross-process MCP continuity test with L2 evidence drill-down. | **Fixed & tested** (separate OS processes: `codex` -> terminate -> `antigravity` + `brain_log_search`/`brain_log_query`). |
| **P2-2** | `brain-core/tests/core_tests.rs` | Needed Git identity edge-case tests for detached HEAD, branch rename, and credentialed remote sanitization. | **Fixed & tested**. |
| **P2-3** | `benchmarks/brainbench/src/main.rs` | Needed explicit scenario categories, `p99_ms`, DB size bytes, environment metadata, honest evaluation scope, and `--scale-100k`. | **Fixed & verified**. |
| **P2-4** | `SECURITY.md`, `docs/architecture/bitter-lesson-hierarchy.md` | Reconcile wording ("mathematically impossible", recorded normalized events vs. raw transcripts, deletion terminology). | **Fixed**. |
| **P2-5** | Live harness validation | Live runs against installed Codex / Antigravity / Claude Code / Cursor / OpenCode binaries. | **Codex (`codex-cli 0.170.0`) & Antigravity (`agy 1.5.12`) live verified on macOS arm64**; Claude Code / Cursor / OpenCode CLIs not installed on target Mac. |
