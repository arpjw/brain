# Architecture Overview

`brain` is designed as an embeddable, local-first persistent memory runtime with a strict acyclic crate dependency graph.

```text
+---------------------------------------------------------------+
|                       AGENT HARNESSES                         |
|   Codex | Claude Code | Cursor | OpenCode | T3 Code | Custom  |
+------------------------------+--------------------------------+
                               |
                MCP (stdio) / Lifecycle Hooks / CLI
                               |
+------------------------------v--------------------------------+
|                        BRAIN RUNTIME                          |
|                                                               |
|  brain-cli / brain-mcp                                        |
|    - Command parsing, config resolution, JSON-RPC 2.0 stdio   |
|    - Harness config generation & hook event ingestion         |
|                              |                                |
|  brain-retrieval                                              |
|    - Hard scope authorization filter (pre-ranking)            |
|    - Safe FTS5 lexical query builder & multi-signal ranker    |
|    - Budgeted context assembly with untrusted-data framing    |
|                              |                                |
|  brain-store                                                  |
|    - Bundled SQLite (WAL mode, busy_timeout, foreign keys)    |
|    - Versioned schema migrations                              |
|    - Transactional CRUD, revisions, conflicts, checkpoints    |
|    - Idempotent event log, JSON/JSONL/Markdown export/import  |
|                              |                                |
|  brain-core                                                   |
|    - Typed Memory ontology, Scope hierarchy, Epistemic status |
|    - Provenance, EvidenceRef, Checkpoint, Handoff, Events     |
|    - Deterministic secret redaction & injection indicators    |
|    - Git-aware project identity                               |
+---------------------------------------------------------------+
```

## Deployment modes

1. **Embedded mode (Implemented):** Rust callers import `brain-core`, `brain-store`, and `brain-retrieval` directly without spawning a daemon.
2. **Standalone mode (Implemented):** `brain` CLI and `brain mcp` open the local SQLite database directly in WAL mode with busy timeouts for safe concurrent access.
3. **Daemon mode (implemented on Unix):** Optional local Unix-domain-socket JSON-RPC with background retention sweeps and bounded IPC. The CLI and MCP server can also open SQLite directly; Windows uses standalone mode.

## Scope inheritance model

Scopes form a strict hierarchy:

```text
Global
  └── Workspace
        └── Repository
              ├── Branch
              └── Worktree
                    └── Task
                          └── Session
```

Authorized visibility rules enforced before retrieval ranking:
- A **Session** query can read its Session, parent Task, Branch/Worktree, Repository, Workspace, and Global memories.
- A **Task** query can read its Task, Branch/Worktree, Repository, Workspace, and Global memories.
- A **Branch** or **Worktree** query can read its Branch/Worktree, parent Repository, Workspace, and Global memories — never sibling branches or unrelated repositories.
- A **Repository** query can read its Repository, parent Workspace, and Global memories — never other repositories or experimental branch-only memories unless explicitly requested.
- A **Workspace** query can read its Workspace and Global memories.
- A **Global** query reads **only** Global memories — it never exposes private repository or branch data.

## Epistemic status & revisions

Memories carry an explicit status (`proposed`, `active`, `verified`, `disputed`, `superseded`, `retracted`, `expired`).
- Default retrieval returns only current states (`proposed`, `active`, `verified`, `disputed`).
- `superseded`, `retracted`, and `expired` memories are excluded by default and remain queryable via `--include-historical` / `include_historical: true`.
- Revising a memory increments its monotonic `revision`, writes an immutable snapshot to `memory_revisions`, and optionally links `supersedes` / `superseded_by` when creating a replacement record.
- Contradictions are recorded explicitly in `memory_conflicts` and exposed via `brain conflicts` / `brain_conflicts` rather than silently overwriting prior knowledge.
