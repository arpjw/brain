# Security Policy

## Scope

`brain` persists engineering context, architectural decisions, and task checkpoints locally. Because persistent memory can contain sensitive project context and influence future AI agent sessions, security and privacy are core design concerns.

See [docs/security/threat-model.md](docs/security/threat-model.md) for the full threat model, trust boundaries, and known limitations.

## Supported versions

`brain` is currently in pre-1.0 development on the `main` branch (`0.1.x`). Security fixes are applied to `main`.

## Security boundaries and guarantees

- **Local-first by default:** No telemetry, analytics, outbound network requests, or remote sync.
- **Hard scope isolation:** Queries specify an authorized scope; repository and branch boundaries are enforced in SQL before retrieval ranking and re-checked in Rust. Revisions, supersession, retraction, conflicts and agent- or CLI-triggered sweeps are checked against the same scope; only the daemon and `brain sweep --all` maintain the whole database. This is an application-level isolation boundary, not an OS sandbox between processes running under the same unrestricted OS user.
- **File permissions:** On macOS and Linux the database files are readable only by their owner (`0600`), and data directories `brain` creates are `0700`. Files from older versions are tightened when opened.
- **Secret redaction:** Deterministic pattern-based redaction runs before persistence for common credential formats (API keys, private keys, JWTs, bearer tokens, credentialed URLs). Pattern-based redaction is defense-in-depth and cannot guarantee catching every novel secret format.
- **Untrusted-data framing:** Retrieved memories and checkpoints are explicitly delimited in `<brain_memory_data trust="untrusted">` as data, not privileged instructions. `brain` never executes remembered commands or grants permissions.
- **Trust levels:** MCP clients cannot mark a memory `verified` or rewrite one that is. Memories imported with `brain team pull` are always `proposed`, whatever the file claims.
- **Deletion & privacy semantics:**
  - **Retraction (logical deletion):** `brain forget <id>` transitions a memory to `retracted` and removes its FTS5 and `memory_embeddings` entries so it cannot resurface in default retrieval while preserving audit history.
  - **Supersession:** Replacing a memory marks the prior record `superseded` and excludes it from default retrieval unless historical lookup is requested.
  - **Physical deletion (`--purge --force`):** Removes memory rows, FTS5 entries, and embeddings from SQLite.
  - **Event privacy purge (`purge_event_scoped`):** Scope-authorized removal of an L2 event cascades to `events_fts`, `event_notes`, and invalidates referencing `hot_cache` entries.
  - **SQLite physical erasure limits:** SQLite row deletion and `VACUUM` cannot guarantee physical disk erasure across SQLite WAL frames, OS page caches, SSD wear leveling, or filesystem snapshots.
- **SQL sandbox & daemon bounds:** Agent-written L2 SQL runs in an ephemeral scope-filtered in-memory SQLite connection with an `AuthAction` authorizer, SQLite resource limits, VM progress handler, 250 ms wall-time cutoff, and 256 KiB output / 16 KiB cell caps. Local Unix daemon IPC enforces `0600` socket permissions, 1 MiB frame limits, and 5-second read/write timeouts.
- **Local inspector:** HTTP requests must match the listening loopback authority; foreign browser origins and cross-site requests are rejected. Mutations require a non-simple request header; responses use a restrictive CSP and are not cached. Request headers are capped at 16 KiB with finite I/O deadlines. This is not authentication for arbitrary local OS processes.

## Reporting a vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities, and never attach private memory databases (`brain.db`) or real credentials to bug reports.

- Use [GitHub private vulnerability reporting](https://github.com/arpjw/brain/security/advisories/new) when available.
- If private reporting is unavailable, request a private contact channel from the [maintainer](https://github.com/arpjw) without revealing vulnerability details in a public issue.

We aim to acknowledge reports promptly, reproduce and fix confirmed issues on `main`, and coordinate disclosure before publishing details.
