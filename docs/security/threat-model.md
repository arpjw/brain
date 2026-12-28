# Security Threat Model

## 1. Trust boundaries

`brain` distinguishes six principals:
1. **OS user:** Owns the local SQLite database and configuration files.
2. **Connected agent / harness:** Invokes MCP tools, CLI commands, or lifecycle hooks on behalf of a session.
3. **Repository:** Untrusted or semi-trusted code checkout; may contain malicious comments, files, or commit messages.
4. **Workspace:** Logical grouping of repositories.
5. **Memory source:** Origin of a memory (`user_declared`, `tool_observed`, `agent_inferred`, `imported`, `hook_ingested`).
6. **External model provider:** Never contacted; `brain` makes no network requests.

**Explicit OS limitation:** `brain` cannot isolate mutually malicious applications running under the same unrestricted OS user account. Any process running as the same OS user can read or modify the SQLite file directly unless the OS provides sandboxing.

## 2. Threat matrix & mitigations

| Threat | Mitigation implemented | Residual risk / limitation |
|---|---|---|
| **Cross-project / cross-branch leakage** | Hard SQL scope predicates applied *before* FTS5 ranking and context assembly; Global queries never read repo-scoped rows. | Misconfigured caller passing an overly broad scope. |
| **Prompt injection / memory poisoning** | Retrieved context is wrapped in explicit `<brain_memory_data trust="untrusted">` delimiters stating memories are data, not instructions. Heuristic indicator detection flags imperative/override patterns (`suspicious_flags`) for inspection. Brain never executes remembered commands or grants permissions. | Heuristic detection cannot catch all adversarial phrasing; downstream LLM compliance remains outside `brain`. |
| **Secret persistence** | Deterministic pre-persistence regex redaction for OpenAI/Anthropic/GitHub/AWS/Stripe/Slack tokens, PEM private keys, JWTs, Bearer headers, and credentialed DB URLs; raw transcripts disabled by default. | Novel or custom secret formats without recognizable prefixes may evade deterministic rules. |
| **SQL injection & FTS5 query injection** | Parameterized `rusqlite` queries everywhere; FTS5 query sanitizer strips/quotes operators and special characters safely. | None known for parameterized paths; continuously tested in security suite. |
| **Path traversal & symlink abuse** | Evidence file paths must be repository-relative and reject `..` components or absolute paths when validated; `brain` never reads arbitrary files referenced in evidence. | Caller-provided `--data-dir` is trusted as OS-user input. |
| **Unbounded payloads / DoS** | Strict hard limits on content (32 KiB), title (256 B), tags (32 tags, 64 B each), evidence refs (32), checkpoint lists, and MCP pagination limits (max 100). | Large valid databases still consume disk proportional to stored memories. |
| **Concurrent revision corruption** | SQLite WAL mode + `busy_timeout = 5000ms` + transactional writes + optimistic concurrency via `expected_revision`. | Multi-host NFS/network filesystems are unsupported for SQLite WAL. |
| **Malicious imports** | Import validates schema version, payload bounds, scope allowlist (cannot silently promote into unauthorized scopes), and runs secret redaction before transactional commit. `brain team pull` maps repository records to the current checkout and stores them as `proposed`, so a repository cannot plant verified memories. | `brain import` keeps the statuses in the file, so only import files you trust. Semantic falsehoods in valid-schema imports still require provenance review. |
| **Local web inspector from an untrusted site** | Loopback host and origin validation, cross-site requests and mutations without the required header rejected, restrictive CSP, no-store response headers, and bounded request heads/timeouts. | Local OS processes are still trusted to access the listener; browser controls do not replace OS isolation. |
| **Deletion / erasure expectations** | Logical deletion (`retracted`) and physical deletion (`--purge`) both remove rows from FTS5 immediately. | SQLite WAL frames, OS page caches, backups, and SSD wear leveling prevent guaranteeing cryptographic disk erasure. |
