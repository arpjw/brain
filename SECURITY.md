# Security Policy

## Scope

`brain` persists engineering context, architectural decisions, and task checkpoints locally. Because persistent memory can influence future AI agent sessions, security and privacy are core architectural requirements.

See [docs/security/threat-model.md](docs/security/threat-model.md) for the formal threat model, trust boundaries, and known limitations.

## Security guarantees and boundaries

- **Local-first by default:** No telemetry, analytics, outbound network requests, or remote sync.
- **Hard scope isolation:** Queries explicitly specify their authorized scope; repository and branch boundaries are enforced before retrieval ranking.
- **Secret redaction:** Deterministic pattern-based redaction runs before persistence for common credential formats (API keys, private keys, JWTs, bearer tokens, credentialed URLs). Automated redaction is defense-in-depth and cannot guarantee catching every secret format.
- **Untrusted-data framing:** Retrieved memories and checkpoints are explicitly delimited as untrusted data, not privileged instructions. `brain` never executes remembered commands or grants permissions.
- **OS-level boundary:** `brain` cannot isolate mutually malicious processes running under the same unrestricted OS user account.
- **Deletion & privacy semantics:**
  - **Retraction (logical deletion):** `brain forget <id>` transitions a memory to `retracted` and removes its FTS5 and `memory_embeddings` entries so it cannot resurface in default lexical or hybrid retrieval while preserving audit history.
  - **Supersession:** Replacing a memory marks the prior record `superseded` and excludes it from default retrieval unless historical lookup is explicitly requested.
  - **Physical deletion (`--purge --force`):** Removes memory rows, FTS5 entries, and embeddings from SQLite.
  - **Event privacy purge (`purge_event_scoped`):** Scope-authorized removal of an L2 event cascades to `events_fts`, `event_notes`, and invalidates referencing `hot_cache` entries.
  - **SQLite physical erasure limits:** SQLite row deletion and `VACUUM` cannot guarantee physical disk erasure across SQLite WAL frames, OS page caches, SSD wear leveling, or filesystem snapshots.
- **SQL sandbox & daemon bounds:** Agent-written L2 SQL runs in an ephemeral scope-filtered in-memory SQLite connection with an `AuthAction` authorizer, SQLite resource limits, VM progress handler, wall-time cutoff, and output byte caps. Local Unix daemon IPC enforces `0600` socket permissions, 1 MiB frame limits, and 5-second read/write timeouts.

## Reporting a vulnerability

This repository is currently private during initial development. Report security issues directly to the repository owner (`arpjw`) rather than opening public disclosures. Include reproduction steps and affected crate/command details.
