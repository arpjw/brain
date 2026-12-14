use brain_core::{BrainError, Result};
use rusqlite::Connection;

pub const LATEST_MIGRATION_VERSION: u32 = 3;

struct Migration {
    version: u32,
    name: &'static str,
    sql: &'static str,
}

const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "initial_schema",
        sql: r"
CREATE TABLE IF NOT EXISTS memories (
    id TEXT PRIMARY KEY NOT NULL,
    schema_version INTEGER NOT NULL,
    kind TEXT NOT NULL,
    scope_kind TEXT NOT NULL,
    scope_key TEXT NOT NULL,
    scope_json TEXT NOT NULL,
    title TEXT,
    content TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    status TEXT NOT NULL,
    provenance_json TEXT NOT NULL,
    evidence_json TEXT NOT NULL,
    tags_json TEXT NOT NULL,
    importance TEXT NOT NULL,
    confidence_json TEXT,
    redaction_count INTEGER NOT NULL DEFAULT 0,
    suspicious_flags_json TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    valid_from TEXT,
    valid_until TEXT,
    revision INTEGER NOT NULL DEFAULT 1,
    supersedes TEXT,
    superseded_by TEXT
);

CREATE INDEX IF NOT EXISTS idx_memories_scope_status ON memories(scope_key, status);
CREATE INDEX IF NOT EXISTS idx_memories_kind ON memories(kind);
CREATE INDEX IF NOT EXISTS idx_memories_content_hash ON memories(scope_key, content_hash);
CREATE INDEX IF NOT EXISTS idx_memories_updated_at ON memories(updated_at DESC);

CREATE VIRTUAL TABLE IF NOT EXISTS memories_fts USING fts5(
    memory_id UNINDEXED,
    scope_key UNINDEXED,
    title,
    content,
    tags,
    tokenize = 'porter unicode61'
);

CREATE TABLE IF NOT EXISTS memory_revisions (
    memory_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    title TEXT,
    content TEXT NOT NULL,
    status TEXT NOT NULL,
    reason TEXT,
    recorded_at TEXT NOT NULL,
    PRIMARY KEY (memory_id, revision),
    FOREIGN KEY (memory_id) REFERENCES memories(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS memory_conflicts (
    id TEXT PRIMARY KEY NOT NULL,
    memory_a TEXT NOT NULL,
    memory_b TEXT NOT NULL,
    scope_key TEXT NOT NULL,
    scope_json TEXT NOT NULL,
    description TEXT NOT NULL,
    status TEXT NOT NULL,
    created_at TEXT NOT NULL,
    resolved_at TEXT,
    FOREIGN KEY (memory_a) REFERENCES memories(id) ON DELETE CASCADE,
    FOREIGN KEY (memory_b) REFERENCES memories(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_conflicts_scope_status ON memory_conflicts(scope_key, status);

CREATE TABLE IF NOT EXISTS sessions (
    id TEXT PRIMARY KEY NOT NULL,
    agent_json TEXT NOT NULL,
    scope_key TEXT NOT NULL,
    scope_json TEXT NOT NULL,
    started_at TEXT NOT NULL,
    ended_at TEXT,
    summary TEXT
);

CREATE TABLE IF NOT EXISTS checkpoints (
    id TEXT PRIMARY KEY NOT NULL,
    task_id TEXT,
    session_id TEXT,
    scope_key TEXT NOT NULL,
    scope_json TEXT NOT NULL,
    agent_json TEXT NOT NULL,
    objective TEXT NOT NULL,
    status TEXT NOT NULL,
    body_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_checkpoints_scope_created ON checkpoints(scope_key, created_at DESC);

CREATE TABLE IF NOT EXISTS handoffs (
    id TEXT PRIMARY KEY NOT NULL,
    scope_key TEXT NOT NULL,
    scope_json TEXT NOT NULL,
    from_agent_json TEXT NOT NULL,
    to_harness TEXT,
    checkpoint_id TEXT,
    summary TEXT NOT NULL,
    memory_ids_json TEXT NOT NULL,
    warnings_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_handoffs_scope_created ON handoffs(scope_key, created_at DESC);

CREATE TABLE IF NOT EXISTS events (
    id TEXT PRIMARY KEY NOT NULL,
    schema_version INTEGER NOT NULL,
    kind TEXT NOT NULL,
    source_json TEXT NOT NULL,
    session_id TEXT,
    scope_key TEXT NOT NULL,
    scope_json TEXT NOT NULL,
    idempotency_key TEXT UNIQUE,
    timestamp TEXT NOT NULL,
    payload_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_events_scope_ts ON events(scope_key, timestamp DESC);

CREATE TABLE IF NOT EXISTS projects (
    repository_id TEXT PRIMARY KEY NOT NULL,
    identity_json TEXT NOT NULL,
    last_seen_at TEXT NOT NULL
);
",
    },
    Migration {
        version: 2,
        name: "embeddings_links_and_access",
        sql: r"
ALTER TABLE memories ADD COLUMN access_count INTEGER NOT NULL DEFAULT 0;
ALTER TABLE memories ADD COLUMN last_accessed_at TEXT;

CREATE TABLE IF NOT EXISTS memory_embeddings (
    memory_id TEXT PRIMARY KEY NOT NULL,
    model TEXT NOT NULL,
    dimensions INTEGER NOT NULL,
    vector_blob BLOB NOT NULL,
    updated_at TEXT NOT NULL,
    FOREIGN KEY (memory_id) REFERENCES memories(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_memory_embeddings_model ON memory_embeddings(model);

CREATE TABLE IF NOT EXISTS memory_links (
    from_id TEXT NOT NULL,
    to_id TEXT NOT NULL,
    relation TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (from_id, to_id, relation),
    FOREIGN KEY (from_id) REFERENCES memories(id) ON DELETE CASCADE,
    FOREIGN KEY (to_id) REFERENCES memories(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_memory_links_to ON memory_links(to_id);
",
    },
    Migration {
        version: 3,
        name: "bitter_lesson_l0_l1_l2_hierarchy",
        sql: r"
CREATE VIRTUAL TABLE IF NOT EXISTS events_fts USING fts5(
    event_id UNINDEXED,
    seq UNINDEXED,
    scope_key UNINDEXED,
    session_id,
    kind,
    payload_text,
    tokenize='unicode61'
);

INSERT INTO events_fts (event_id, seq, scope_key, session_id, kind, payload_text)
SELECT id, rowid, scope_key, COALESCE(session_id, ''), kind, payload_json
FROM events;

CREATE TABLE IF NOT EXISTS hot_cache (
    cache_key TEXT NOT NULL,
    scope_key TEXT NOT NULL,
    scope_json TEXT NOT NULL,
    value TEXT NOT NULL,
    source_event_seqs_json TEXT NOT NULL DEFAULT '[]',
    access_count INTEGER NOT NULL DEFAULT 0,
    invalidated_at TEXT,
    invalidated_by_seq INTEGER,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (cache_key, scope_key)
);

CREATE INDEX IF NOT EXISTS idx_hot_cache_scope
    ON hot_cache(scope_key, invalidated_at, access_count DESC);

CREATE TABLE IF NOT EXISTS session_episodes (
    session_id TEXT NOT NULL,
    scope_key TEXT NOT NULL,
    scope_json TEXT NOT NULL,
    summary TEXT NOT NULL,
    first_seq INTEGER NOT NULL,
    last_seq INTEGER NOT NULL,
    event_count INTEGER NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (session_id, scope_key)
);

CREATE INDEX IF NOT EXISTS idx_session_episodes_scope
    ON session_episodes(scope_key, last_seq DESC);

CREATE TABLE IF NOT EXISTS event_notes (
    id TEXT PRIMARY KEY NOT NULL,
    event_seq INTEGER NOT NULL,
    event_id TEXT NOT NULL,
    scope_key TEXT NOT NULL,
    scope_json TEXT NOT NULL,
    note TEXT NOT NULL,
    author TEXT NOT NULL,
    created_at TEXT NOT NULL,
    FOREIGN KEY (event_id) REFERENCES events(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_event_notes_seq
    ON event_notes(scope_key, event_seq);
",
    },
];

/// Apply all pending forward-only migrations transactionally.
///
/// Never deletes or resets an existing database on failure.
pub fn run_migrations(conn: &mut Connection) -> Result<u32> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            applied_at TEXT NOT NULL
        );",
    )
    .map_err(|e| BrainError::Migration(format!("failed to ensure schema_migrations table: {e}")))?;

    let current: u32 = conn
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get(0),
        )
        .map_err(|e| {
            BrainError::Migration(format!("failed to read current schema version: {e}"))
        })?;

    if current > LATEST_MIGRATION_VERSION {
        return Err(BrainError::Migration(format!(
            "database schema version {current} is newer than supported version {LATEST_MIGRATION_VERSION}; upgrade brain before opening this database"
        )));
    }

    for migration in MIGRATIONS {
        if migration.version <= current {
            continue;
        }
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| {
                BrainError::Migration(format!(
                    "failed to start transaction for migration {}: {e}",
                    migration.version
                ))
            })?;
        let already_applied: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM schema_migrations WHERE version = ?1",
                rusqlite::params![migration.version],
                |r| r.get(0),
            )
            .map_err(|e| {
                BrainError::Migration(format!(
                    "failed to check migration {} state: {e}",
                    migration.version
                ))
            })?;
        if already_applied > 0 {
            continue;
        }
        tx.execute_batch(migration.sql).map_err(|e| {
            BrainError::Migration(format!(
                "migration {} ({}) failed; database left intact: {e}",
                migration.version, migration.name
            ))
        })?;
        tx.execute(
            "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
            rusqlite::params![
                migration.version,
                migration.name,
                chrono::Utc::now().to_rfc3339()
            ],
        )
        .map_err(|e| {
            BrainError::Migration(format!(
                "failed to record migration {}: {e}",
                migration.version
            ))
        })?;
        tx.commit().map_err(|e| {
            BrainError::Migration(format!(
                "failed to commit migration {}: {e}",
                migration.version
            ))
        })?;
    }

    Ok(LATEST_MIGRATION_VERSION)
}

pub fn current_version(conn: &Connection) -> Result<u32> {
    conn.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |row| row.get(0),
    )
    .map_err(|e| BrainError::Storage(format!("failed to query schema version: {e}")))
}
