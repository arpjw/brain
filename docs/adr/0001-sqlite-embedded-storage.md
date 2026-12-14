# ADR 0001: Bundled SQLite with WAL Mode and FTS5 as Default Persistence Engine

- **Status:** Accepted
- **Date:** 2026-12-13

## Context

`brain` must operate locally without external services (PostgreSQL, Redis, Docker, hosted vector DBs), support concurrent reads/writes from multiple CLI/MCP processes, provide fast lexical full-text search, and maintain transactional revision history.

## Decision

Use `rusqlite` with the `bundled` feature (compiling SQLite + FTS5 directly into the binary) configured with:
- `PRAGMA journal_mode = WAL;`
- `PRAGMA foreign_keys = ON;`
- `PRAGMA busy_timeout = 5000;`
- `PRAGMA synchronous = NORMAL;`
- Explicit `schema_migrations` table with forward-only transactional migrations.

## Consequences

- **Positive:** Zero external database setup; single-binary distribution; ACID transactions; battle-tested FTS5 BM25 ranking; safe multi-process concurrency on local filesystems.
- **Negative:** Slightly longer initial Rust compile time (compiling bundled SQLite once); WAL mode is unsuitable for network filesystems (NFS/SMB); physical deletion cannot guarantee disk-level erasure across WAL/SSD layers (documented in `SECURITY.md`).
