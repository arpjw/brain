# ADR 0003: Synchronous Rust Core and Direct JSON-RPC 2.0 MCP Stdio Server

- **Status:** Accepted
- **Date:** 2026-12-13

## Context

`brain` needs a fast CLI (<100ms startup) and a standards-compliant Model Context Protocol (MCP) stdio server. Heavy async frameworks (`tokio` + macro-heavy MCP SDKs) add compile time, binary size, and complexity without benefit for local embedded SQLite + line-delimited stdio JSON-RPC.

## Decision

Keep `brain-core`, `brain-store`, `brain-retrieval`, `brain-mcp`, and `brain-cli` synchronous Rust. Implement MCP over stdio directly using `serde_json` over buffered `stdin`/`stdout` (newline-delimited JSON-RPC 2.0), supporting MCP protocol version negotiation (`2024-11-05` and `2025-03-26`), `initialize`, `notifications/initialized`, `ping`, `tools/list`, `tools/call`, `resources/list`, and `resources/read`.

## Consequences

- **Positive:** Minimal dependency tree; single-digit-millisecond CLI startup; deterministic, trivial-to-test stdio protocol layer using in-memory `BufRead`/`Write` streams.
- **Negative:** If an HTTP/SSE daemon transport is added in Milestone 9, async (`tokio`/`axum`) will be introduced only inside `brain-daemon`, keeping the core crates dependency-light.
