# AGENTS.md

Operational guide for AI agents and engineers contributing to `brain`.

## Mission

`brain` is a local-first, cross-agent persistent memory runtime written in Rust.

**Agents are interchangeable. Their accumulated knowledge should not be.**

## Workspace architecture

Dependency direction is strictly acyclic:

```text
brain-core (domain types, validation, scope hierarchy, secret redaction, git identity)
  <- brain-store (SQLite WAL persistence, versioned migrations, FTS5, revisions, checkpoints, events, import/export)
    <- brain-retrieval (hard-scoped lexical search, multi-signal ranking, budgeted context assembly)
      <- brain-mcp (JSON-RPC 2.0 MCP stdio server)
      <- brain-cli (CLI binary, config, hook ingestion, harness integration config generators)
      <- brainbench (deterministic cross-agent evaluation and latency benchmark suite)
```

`brain-core` must never depend on storage, CLI, MCP, harness adapters, or any model provider.

## Core invariants

1. Works without network access by default (`allow_network = false`, `telemetry = false`).
2. Works without a language model or external database (bundled SQLite with WAL + FTS5).
3. Scope isolation is enforced as a hard SQL/filter constraint before ranking; unauthorized scopes never leak.
4. Every durable memory carries explicit `Provenance`.
5. Revisions preserve history; superseded/retracted/expired memories are excluded from default current-context retrieval.
6. Retrieved memories are framed as untrusted data and never grant privileges or execute instructions.
7. Deterministic secret redaction runs before persistence.
8. Deletion updates associated FTS5 indexes; SQLite/WAL physical erasure limitations are documented honestly.
9. Concurrent updates use SQLite WAL + busy timeouts + optimistic revision checks.
10. `#![forbid(unsafe_code)]` is enforced workspace-wide.

## Development commands

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run --bin brain -- --help
cargo run --bin brainbench
```

## Testing requirements

- Every storage or schema change requires migration and round-trip integration tests.
- Scope isolation, revision monotonicity, and supersession exclusion are verified via property-based tests (`proptest`).
- Security fixtures use synthetic credentials only—never real secrets.
- Do not weaken tests or suppress lints globally to make code pass.

## Coding conventions

- Stable Rust, edition 2024, zero `unsafe`.
- Prefer explicit error types (`thiserror`) over stringly-typed errors in library crates.
- Keep dependencies minimal; avoid unnecessary async runtimes where synchronous I/O is simpler and faster.
- Do not add placeholder implementations for advertised features. Clearly mark status in `docs/STATUS.md`.

## Resuming development

1. Read `docs/STATUS.md` for current milestone status, test results, and next steps.
2. Review `docs/adr/` before altering storage, scoping, MCP protocol, or security boundaries.
3. Run `cargo test --workspace` to verify a clean baseline before editing.
