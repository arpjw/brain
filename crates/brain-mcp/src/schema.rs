use serde_json::{Value, json};

/// Return the MCP `tools/list` definitions with concise descriptions and strict JSON Schemas.
pub fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "brain_remember",
            "description": "Persist a structured memory (decision, semantic fact, negative finding, procedure, episodic event, working state, or preference) with provenance and automatic secret redaction.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "content": { "type": "string", "description": "Memory content (max 32 KiB)." },
                    "kind": {
                        "type": "string",
                        "enum": ["semantic", "episodic", "procedural", "decision", "working", "preference", "negative"],
                        "default": "semantic"
                    },
                    "title": { "type": "string", "description": "Optional short title (max 256 bytes)." },
                    "scope": { "type": "string", "description": "Optional scope: global, repo, branch, task:<id>, or session:<id>. Defaults to the repository, so the memory is visible on every branch." },
                    "importance": { "type": "string", "enum": ["low", "normal", "high", "critical"], "default": "normal" },
                    "tags": { "type": "array", "items": { "type": "string" } },
                    "supersedes": { "type": "string", "description": "Optional MemoryId that this new memory supersedes." },
                    "source_kind": { "type": "string", "enum": ["user_declared", "tool_observed", "agent_inferred"], "default": "agent_inferred" },
                    "files": { "type": "array", "items": { "type": "string" }, "description": "Existing repository-relative files this memory depends on. `brain stale` flags the memory when they change." },
                    "harness": { "type": "string", "description": "Calling agent harness name (e.g. codex, claude-code, cursor)." }
                },
                "required": ["content"]
            }
        }),
        json!({
            "name": "brain_recall",
            "description": "Search authorized persistent memories using scoped lexical retrieval and multi-signal ranking. Excludes superseded/retracted memories unless include_historical is true.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Natural language or keyword query." },
                    "scope": { "type": "string", "description": "Optional scope within authorized boundary." },
                    "kinds": { "type": "array", "items": { "type": "string" } },
                    "tags": { "type": "array", "items": { "type": "string" } },
                    "include_historical": { "type": "boolean", "default": false },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 10 },
                    "offset": { "type": "integer", "minimum": 0, "default": 0 }
                },
                "required": ["query"]
            }
        }),
        json!({
            "name": "brain_context",
            "description": "Assemble a compact, token-budgeted context package for the current project/task (decisions, active checkpoint, handoff, negative knowledge, facts) framed as untrusted data.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "task": { "type": "string" },
                    "scope": { "type": "string" },
                    "relevant_files": { "type": "array", "items": { "type": "string" } },
                    "token_budget": { "type": "integer", "minimum": 128, "maximum": 32000, "default": 4000 }
                }
            }
        }),
        json!({
            "name": "brain_checkpoint",
            "description": "Create a structured task checkpoint for cross-session and cross-agent continuity.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "objective": { "type": "string" },
                    "status": { "type": "string", "default": "in_progress" },
                    "completed": { "type": "array", "items": { "type": "string" } },
                    "remaining": { "type": "array", "items": { "type": "string" } },
                    "blockers": { "type": "array", "items": { "type": "string" } },
                    "relevant_files": { "type": "array", "items": { "type": "string" } },
                    "decisions": { "type": "array", "items": { "type": "string" } },
                    "failed_attempts": { "type": "array", "items": { "type": "string" } },
                    "next_action": { "type": "string" },
                    "scope": { "type": "string" },
                    "harness": { "type": "string" }
                },
                "required": ["objective"]
            }
        }),
        json!({
            "name": "brain_handoff",
            "description": "Create or retrieve a cross-agent handoff package (never grants privileges or auto-executes instructions).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["create", "latest"], "default": "latest" },
                    "summary": { "type": "string", "description": "Required when action=create." },
                    "to_harness": { "type": "string" },
                    "checkpoint_id": { "type": "string" },
                    "warnings": { "type": "array", "items": { "type": "string" } },
                    "scope": { "type": "string" },
                    "harness": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "brain_revise",
            "description": "Revise an existing memory's content, title, status, or tags with optional optimistic revision checking.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "memory_id": { "type": "string" },
                    "expected_revision": { "type": "integer", "minimum": 1 },
                    "title": { "type": "string" },
                    "content": { "type": "string" },
                    "status": { "type": "string", "enum": ["proposed", "active", "disputed", "superseded", "retracted", "expired"], "description": "Only the user can mark a memory verified, with the brain CLI." },
                    "tags": { "type": "array", "items": { "type": "string" } },
                    "reason": { "type": "string" }
                },
                "required": ["memory_id"]
            }
        }),
        json!({
            "name": "brain_forget",
            "description": "Logically retract a memory within the authorized scope and remove it from active search indexes.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "memory_id": { "type": "string" },
                    "reason": { "type": "string" }
                },
                "required": ["memory_id"]
            }
        }),
        json!({
            "name": "brain_history",
            "description": "Inspect immutable revision history for a specific memory within the authorized scope.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "memory_id": { "type": "string" }
                },
                "required": ["memory_id"]
            }
        }),
        json!({
            "name": "brain_conflicts",
            "description": "List, resolve, or dismiss memory contradictions in the authorized scope.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "resolve", "dismiss"], "default": "list" },
                    "conflict_id": { "type": "string" },
                    "open_only": { "type": "boolean", "default": true }
                }
            }
        }),
        json!({
            "name": "brain_link",
            "description": "Create or list directed links between memories (e.g. 'implies', 'depends_on', 'blocks').",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["create", "list"], "default": "create" },
                    "from_id": { "type": "string" },
                    "to_id": { "type": "string" },
                    "relation": { "type": "string" },
                    "memory_id": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "brain_sweep",
            "description": "Expire memories past valid_until or past the Working memory TTL, within the authorized scope.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "working_ttl_hours": { "type": "integer", "default": 168 }
                }
            }
        }),
        json!({
            "name": "brain_status",
            "description": "Return storage and memory counts for the authorized scope.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }),
        json!({
            "name": "brain_log_describe",
            "description": "Inspect immutable L2 event-log kinds, payload schemas, sequence range, and sample records in the authorized scope.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }),
        json!({
            "name": "brain_log_search",
            "description": "Run SQLite FTS5 full-text search over the immutable L2 event log, returning ranked high-scent snippets with event seq and session IDs.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "limit": { "type": "integer", "default": 20 }
                },
                "required": ["query"]
            }
        }),
        json!({
            "name": "brain_log_read",
            "description": "Read a verbatim window of immutable L2 events (from_seq..=to_seq) in the authorized scope.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "from_seq": { "type": "integer", "minimum": 1 },
                    "to_seq": { "type": "integer", "minimum": 1 },
                    "session_id": { "type": "string" },
                    "limit": { "type": "integer", "default": 50 }
                },
                "required": ["from_seq", "to_seq"]
            }
        }),
        json!({
            "name": "brain_log_query",
            "description": "Run a strictly read-only SQL SELECT/WITH query over an isolated authorized-scope sandbox (tables: events, memories, sessions, hot_cache, event_notes).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "sql": { "type": "string" },
                    "limit": { "type": "integer", "default": 100 }
                },
                "required": ["sql"]
            }
        }),
        json!({
            "name": "brain_sessions_list",
            "description": "List past sessions in the authorized scope with L1 episode summaries and L2 sequence bounds.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "default": 25 }
                }
            }
        }),
        json!({
            "name": "brain_cache",
            "description": "Manage the L0 hot cache (zero-hop materialized views with L2 event-seq provenance and event-driven invalidation).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "set", "invalidate"], "default": "list" },
                    "key": { "type": "string" },
                    "value": { "type": "string" },
                    "source_event_seqs": { "type": "array", "items": { "type": "integer" } },
                    "invalidated_by_seq": { "type": "integer" },
                    "include_invalidated": { "type": "boolean", "default": false }
                }
            }
        }),
        json!({
            "name": "brain_event_note",
            "description": "Attach or list L1 annotation notes on immutable L2 event sequences.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["add", "list"], "default": "list" },
                    "event_seq": { "type": "integer" },
                    "note": { "type": "string" },
                    "from_seq": { "type": "integer" },
                    "to_seq": { "type": "integer" }
                }
            }
        }),
        json!({
            "name": "brain_blame",
            "description": "Explain why a repository-relative file exists by joining decisions, negative knowledge, L2 events, and git log commits.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "file": { "type": "string" }
                },
                "required": ["file"]
            }
        }),
    ]
}

/// Return MCP `resources/list` definitions.
pub fn resource_definitions() -> Vec<Value> {
    vec![
        json!({
            "uri": "brain://context/current",
            "name": "Current Project Memory Context",
            "description": "Budgeted persistent memory context package (decisions, active checkpoint, negative knowledge, facts) for the current project.",
            "mimeType": "text/plain"
        }),
        json!({
            "uri": "brain://status",
            "name": "Brain Runtime Status",
            "description": "JSON summary of stored memories, checkpoints, handoffs, and open conflicts in the current scope.",
            "mimeType": "application/json"
        }),
    ]
}
