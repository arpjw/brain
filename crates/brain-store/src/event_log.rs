//! Bitter-Lesson three-tier memory hierarchy over the immutable L2 event log:
//!
//! - **L0 (Hot Cache)**: Zero-hop materialized key/value views with event-sequence provenance,
//!   access-frequency ranking, and event-driven invalidation.
//! - **L1 (High-Scent Index)**: Session episode summaries and event annotations pointing directly
//!   into immutable event sequence ranges (`first_seq..=last_seq`).
//! - **L2 (Immutable Event Log)**: Append-only event store with SQLite FTS5 ranked snippet search,
//!   verbatim window reads (`from_seq..=to_seq`), schema introspection, and strictly scoped
//!   read-only SQL queries executed inside an isolated ephemeral in-memory sandbox.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use brain_core::{BrainError, EventId, MemoryScope, Result, redact_text, validate_scope};
use chrono::{DateTime, Utc};
use rusqlite::{
    Connection, OptionalExtension,
    hooks::{AuthAction, Authorization},
    limits::Limit,
    params,
    types::ValueRef,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::BrainStore;

const MAX_SQL_RESULT_ROWS: usize = 200;
const MAX_SQL_RESULT_BYTES: usize = 256 * 1024;
const MAX_SQL_CELL_BYTES: usize = 16 * 1024;
const MAX_SQL_STATEMENT_BYTES: usize = 4096;
const MAX_SQL_PROGRESS_TICKS: u64 = 500; // 500 * 1,000 VM ops = 500,000 SQLite VM ops
const MAX_SQL_WALL_TIME: Duration = Duration::from_millis(250);
const MAX_SANDBOX_ROWS_PER_TABLE: usize = 25_000;

/// Single immutable record from the L2 event log.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventRecord {
    pub seq: u64,
    pub id: EventId,
    pub kind: String,
    pub session_id: Option<String>,
    pub scope_key: String,
    pub timestamp: DateTime<Utc>,
    pub source: Value,
    pub payload: Value,
}

/// High-scent FTS5 search hit over the L2 event log.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventSearchHit {
    pub seq: u64,
    pub event_id: String,
    pub session_id: Option<String>,
    pub kind: String,
    pub timestamp: DateTime<Utc>,
    pub snippet: String,
    pub bm25: f64,
}

/// Summary statistics for a single event kind in the authorized scope.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventKindStat {
    pub kind: String,
    pub count: u64,
    pub payload_fields: Vec<String>,
}

/// Schema and sample overview returned by `describe_events`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventLogDescription {
    pub total_events: u64,
    pub min_seq: Option<u64>,
    pub max_seq: Option<u64>,
    pub kinds: Vec<EventKindStat>,
    pub sample_events: Vec<EventRecord>,
    pub sql_tables: Vec<String>,
}

/// L1 high-scent summary of a past session pointing into L2 sequence bounds.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSummary {
    pub session_id: String,
    pub first_seq: u64,
    pub last_seq: u64,
    pub event_count: u64,
    pub started_at: DateTime<Utc>,
    pub ended_at: DateTime<Utc>,
    pub episode_summary: Option<String>,
}

/// L0 hot cache entry with provenance references to immutable L2 event sequences.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HotCacheEntry {
    pub key: String,
    pub scope_key: String,
    pub value: String,
    pub source_event_seqs: Vec<u64>,
    pub access_count: u64,
    pub invalidated_at: Option<DateTime<Utc>>,
    pub invalidated_by_seq: Option<u64>,
    pub updated_at: DateTime<Utc>,
}

/// L1 annotation attached by a task agent to a specific immutable L2 event sequence.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventNote {
    pub id: String,
    pub event_seq: u64,
    pub event_id: String,
    pub scope_key: String,
    pub note: String,
    pub author: String,
    pub created_at: DateTime<Utc>,
}

/// Structured output of a sandboxed read-only SQL query over authorized-scope tables.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SqlQueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
    pub row_count: usize,
    pub truncated: bool,
}

impl BrainStore {
    /// Inspect event kinds, observed JSON payload fields, sequence range, and samples in scope.
    pub fn describe_events(&self, authorized_scope: &MemoryScope) -> Result<EventLogDescription> {
        validate_scope(authorized_scope)?;
        let keys = authorized_scope.authorized_read_keys();
        let ph = placeholders(keys.len());
        let sql = format!(
            "SELECT rowid, id, kind, session_id, scope_key, timestamp, source_json, payload_json
             FROM events
             WHERE scope_key IN ({ph})
             ORDER BY rowid ASC"
        );
        let mut stmt = self
            .connection()
            .prepare(&sql)
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(keys.iter()), row_to_event_record)
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        let mut total = 0u64;
        let mut min_seq: Option<u64> = None;
        let mut max_seq: Option<u64> = None;
        let mut kind_counts: BTreeMap<String, u64> = BTreeMap::new();
        let mut kind_fields: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut samples = Vec::new();

        for r in rows {
            let rec = r.map_err(|e| BrainError::Storage(e.to_string()))?;
            total += 1;
            min_seq = Some(min_seq.map_or(rec.seq, |m| m.min(rec.seq)));
            max_seq = Some(max_seq.map_or(rec.seq, |m| m.max(rec.seq)));
            *kind_counts.entry(rec.kind.clone()).or_insert(0) += 1;
            if let Some(obj) = rec.payload.as_object() {
                let entry = kind_fields.entry(rec.kind.clone()).or_default();
                for k in obj.keys() {
                    entry.insert(k.clone());
                }
            }
            if samples.len() < 5 {
                samples.push(rec);
            }
        }

        let kinds = kind_counts
            .into_iter()
            .map(|(kind, count)| EventKindStat {
                payload_fields: kind_fields
                    .remove(&kind)
                    .map(|s| s.into_iter().collect())
                    .unwrap_or_default(),
                kind,
                count,
            })
            .collect();

        Ok(EventLogDescription {
            total_events: total,
            min_seq,
            max_seq,
            kinds,
            sample_events: samples,
            sql_tables: vec![
                "events".into(),
                "memories".into(),
                "sessions".into(),
                "hot_cache".into(),
                "event_notes".into(),
            ],
        })
    }

    /// Run SQLite FTS5 full-text search over the L2 event log, returning high-scent snippets.
    pub fn search_events(
        &self,
        authorized_scope: &MemoryScope,
        query: &str,
        limit: usize,
    ) -> Result<Vec<EventSearchHit>> {
        validate_scope(authorized_scope)?;
        let sanitized = sanitize_fts_query(query);
        if sanitized.is_empty() {
            return Ok(Vec::new());
        }
        let keys = authorized_scope.authorized_read_keys();
        let ph = placeholders(keys.len());
        let lim = limit.clamp(1, 100) as i64;
        let sql = format!(
            "SELECT f.seq, f.event_id, e.session_id, e.kind, e.timestamp,
                    snippet(events_fts, 5, '[', ']', '...', 24),
                    bm25(events_fts)
             FROM events_fts f
             JOIN events e ON e.id = f.event_id
             WHERE events_fts MATCH ?1
               AND e.scope_key IN ({ph})
             ORDER BY bm25(events_fts) ASC, f.seq DESC
             LIMIT ?{}",
            keys.len() + 2
        );
        let mut param_values: Vec<rusqlite::types::Value> = Vec::with_capacity(keys.len() + 2);
        param_values.push(rusqlite::types::Value::Text(sanitized));
        for k in &keys {
            param_values.push(rusqlite::types::Value::Text(k.clone()));
        }
        param_values.push(rusqlite::types::Value::Integer(lim));

        let mut stmt = self
            .connection()
            .prepare(&sql)
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(param_values), |row| {
                let seq: i64 = row.get(0)?;
                let event_id: String = row.get(1)?;
                let session_id: Option<String> = row.get(2)?;
                let kind: String = row.get(3)?;
                let ts_s: String = row.get(4)?;
                let snippet: String = row.get(5)?;
                let bm25: f64 = row.get(6)?;
                Ok((seq, event_id, session_id, kind, ts_s, snippet, bm25))
            })
            .map_err(|e| BrainError::Storage(format!("event FTS search failed: {e}")))?;

        let mut out = Vec::new();
        for r in rows {
            let (seq, event_id, session_id, kind, ts_s, snippet, bm25) =
                r.map_err(|e| BrainError::Storage(e.to_string()))?;
            out.push(EventSearchHit {
                seq: seq.max(0) as u64,
                event_id,
                session_id,
                kind,
                timestamp: parse_ts(&ts_s)?,
                snippet,
                bm25,
            });
        }
        Ok(out)
    }

    /// Read a verbatim contiguous window of L2 events (`from_seq..=to_seq`) in the authorized scope.
    pub fn read_event_window(
        &self,
        authorized_scope: &MemoryScope,
        from_seq: u64,
        to_seq: u64,
        session_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<EventRecord>> {
        validate_scope(authorized_scope)?;
        let keys = authorized_scope.authorized_read_keys();
        let ph = placeholders(keys.len());
        let lim = limit.clamp(1, 200) as i64;
        let mut param_values: Vec<rusqlite::types::Value> = Vec::new();
        for k in &keys {
            param_values.push(rusqlite::types::Value::Text(k.clone()));
        }
        param_values.push(rusqlite::types::Value::Integer(from_seq as i64));
        param_values.push(rusqlite::types::Value::Integer(to_seq as i64));

        let session_clause = if let Some(sid) = session_id {
            param_values.push(rusqlite::types::Value::Text(sid.to_string()));
            format!(" AND session_id = ?{}", param_values.len())
        } else {
            String::new()
        };
        param_values.push(rusqlite::types::Value::Integer(lim));
        let lim_idx = param_values.len();

        let sql = format!(
            "SELECT rowid, id, kind, session_id, scope_key, timestamp, source_json, payload_json
             FROM events
             WHERE scope_key IN ({ph})
               AND rowid >= ?{}
               AND rowid <= ?{}
               {session_clause}
             ORDER BY rowid ASC
             LIMIT ?{lim_idx}",
            keys.len() + 1,
            keys.len() + 2
        );
        let mut stmt = self
            .connection()
            .prepare(&sql)
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(
                rusqlite::params_from_iter(param_values),
                row_to_event_record,
            )
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| BrainError::Storage(e.to_string()))?);
        }
        Ok(out)
    }

    /// List past sessions in the authorized scope with L1 episode summaries and L2 sequence bounds.
    pub fn list_sessions(
        &self,
        authorized_scope: &MemoryScope,
        since: Option<DateTime<Utc>>,
        until: Option<DateTime<Utc>>,
        limit: usize,
    ) -> Result<Vec<SessionSummary>> {
        validate_scope(authorized_scope)?;
        let keys = authorized_scope.authorized_read_keys();
        let ph = placeholders(keys.len());
        let lim = limit.clamp(1, 200) as i64;
        let mut param_values: Vec<rusqlite::types::Value> = keys
            .iter()
            .cloned()
            .map(rusqlite::types::Value::Text)
            .collect();

        let mut date_clauses = String::new();
        if let Some(s) = since {
            param_values.push(rusqlite::types::Value::Text(s.to_rfc3339()));
            let _ = write!(date_clauses, " AND e.timestamp >= ?{}", param_values.len());
        }
        if let Some(u) = until {
            param_values.push(rusqlite::types::Value::Text(u.to_rfc3339()));
            let _ = write!(date_clauses, " AND e.timestamp <= ?{}", param_values.len());
        }
        param_values.push(rusqlite::types::Value::Integer(lim));
        let lim_idx = param_values.len();

        let sql = format!(
            "SELECT COALESCE(e.session_id, 'unscoped'),
                    MIN(e.rowid), MAX(e.rowid), COUNT(*),
                    MIN(e.timestamp), MAX(e.timestamp),
                    MAX(ep.summary)
             FROM events e
             LEFT JOIN session_episodes ep
               ON ep.session_id = COALESCE(e.session_id, 'unscoped')
              AND ep.scope_key = e.scope_key
             WHERE e.scope_key IN ({ph}) {date_clauses}
             GROUP BY COALESCE(e.session_id, 'unscoped')
             ORDER BY MAX(e.rowid) DESC
             LIMIT ?{lim_idx}"
        );

        let mut stmt = self
            .connection()
            .prepare(&sql)
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(param_values), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, Option<String>>(6)?,
                ))
            })
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        let mut out = Vec::new();
        for r in rows {
            let (sid, first_seq, last_seq, count, start_s, end_s, summary) =
                r.map_err(|e| BrainError::Storage(e.to_string()))?;
            out.push(SessionSummary {
                session_id: sid,
                first_seq: first_seq.max(0) as u64,
                last_seq: last_seq.max(0) as u64,
                event_count: count.max(0) as u64,
                started_at: parse_ts(&start_s)?,
                ended_at: parse_ts(&end_s)?,
                episode_summary: summary,
            });
        }
        Ok(out)
    }

    /// Execute a strictly read-only SQL query over an isolated in-memory sandbox populated
    /// exclusively with rows authorized for `authorized_scope`.
    ///
    /// Defense-in-depth protections enforced on the ephemeral sandbox:
    /// - Only rows matching `authorized_scope` are copied into the in-memory DB.
    /// - `PRAGMA query_only = ON` + SQLite C-level authorizer allowlist (`SELECT`, `READ`,
    ///   `RECURSIVE`, and safe scalar/aggregate functions; blocks `load_extension`,
    ///   `zeroblob`, `randomblob`, `ATTACH`, `PRAGMA`, and all DML/DDL).
    /// - SQLite engine limits (`SQLITE_LIMIT_LENGTH`, `SQLITE_LIMIT_SQL_LENGTH`,
    ///   `SQLITE_LIMIT_EXPR_DEPTH`, `SQLITE_LIMIT_COMPOUND_SELECT`, `SQLITE_LIMIT_ATTACHED`).
    /// - SQLite progress handler aborting runaway CTEs/joins after 500k VM steps or 250ms.
    /// - Strict output row count (`<= 200`) and serialized result byte budget (`<= 256 KiB`).
    pub fn query_events_readonly(
        &self,
        authorized_scope: &MemoryScope,
        sql: &str,
        max_rows: usize,
    ) -> Result<SqlQueryResult> {
        validate_scope(authorized_scope)?;
        validate_readonly_sql(sql)?;

        let mut sandbox = Connection::open_in_memory()
            .map_err(|e| BrainError::Storage(format!("failed to open SQL sandbox: {e}")))?;
        sandbox
            .execute_batch(
                "CREATE TABLE events (
                    seq INTEGER PRIMARY KEY,
                    id TEXT NOT NULL,
                    kind TEXT NOT NULL,
                    session_id TEXT,
                    scope_key TEXT NOT NULL,
                    timestamp TEXT NOT NULL,
                    source_json TEXT NOT NULL,
                    payload_json TEXT NOT NULL
                );
                CREATE TABLE memories (
                    id TEXT PRIMARY KEY,
                    kind TEXT NOT NULL,
                    status TEXT NOT NULL,
                    scope_key TEXT NOT NULL,
                    title TEXT,
                    content TEXT NOT NULL,
                    importance TEXT NOT NULL,
                    revision INTEGER NOT NULL,
                    access_count INTEGER NOT NULL,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE sessions (
                    session_id TEXT NOT NULL,
                    first_seq INTEGER NOT NULL,
                    last_seq INTEGER NOT NULL,
                    event_count INTEGER NOT NULL,
                    started_at TEXT NOT NULL,
                    ended_at TEXT NOT NULL,
                    episode_summary TEXT
                );
                CREATE TABLE hot_cache (
                    cache_key TEXT NOT NULL,
                    scope_key TEXT NOT NULL,
                    value TEXT NOT NULL,
                    source_event_seqs_json TEXT NOT NULL,
                    access_count INTEGER NOT NULL,
                    invalidated_at TEXT,
                    invalidated_by_seq INTEGER,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE event_notes (
                    id TEXT PRIMARY KEY,
                    event_seq INTEGER NOT NULL,
                    event_id TEXT NOT NULL,
                    scope_key TEXT NOT NULL,
                    note TEXT NOT NULL,
                    author TEXT NOT NULL,
                    created_at TEXT NOT NULL
                );",
            )
            .map_err(|e| BrainError::Storage(format!("failed to init SQL sandbox: {e}")))?;

        let keys = authorized_scope.authorized_read_keys();
        let ph = placeholders(keys.len());

        // Copy authorized events
        {
            let q = format!(
                "SELECT rowid, id, kind, session_id, scope_key, timestamp, source_json, payload_json
                 FROM events WHERE scope_key IN ({ph}) ORDER BY rowid DESC LIMIT {MAX_SANDBOX_ROWS_PER_TABLE}"
            );
            let mut src = self
                .connection()
                .prepare(&q)
                .map_err(|e| BrainError::Storage(e.to_string()))?;
            let mut dst = sandbox
                .prepare(
                    "INSERT INTO events (seq, id, kind, session_id, scope_key, timestamp, source_json, payload_json)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )
                .map_err(|e| BrainError::Storage(e.to_string()))?;
            let rows = src
                .query_map(rusqlite::params_from_iter(keys.iter()), |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, String>(7)?,
                    ))
                })
                .map_err(|e| BrainError::Storage(e.to_string()))?;
            for r in rows {
                let (seq, id, kind, sid, sk, ts, sj, pj) =
                    r.map_err(|e| BrainError::Storage(e.to_string()))?;
                dst.execute(params![seq, id, kind, sid, sk, ts, sj, pj])
                    .map_err(|e| BrainError::Storage(e.to_string()))?;
            }
        }

        // Copy authorized memories
        {
            let q = format!(
                "SELECT id, kind, status, scope_key, title, content, importance, revision, access_count, created_at, updated_at
                 FROM memories WHERE scope_key IN ({ph}) ORDER BY updated_at DESC LIMIT {MAX_SANDBOX_ROWS_PER_TABLE}"
            );
            let mut src = self
                .connection()
                .prepare(&q)
                .map_err(|e| BrainError::Storage(e.to_string()))?;
            let mut dst = sandbox
                .prepare(
                    "INSERT INTO memories (id, kind, status, scope_key, title, content, importance, revision, access_count, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                )
                .map_err(|e| BrainError::Storage(e.to_string()))?;
            let rows = src
                .query_map(rusqlite::params_from_iter(keys.iter()), |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, i64>(7)?,
                        r.get::<_, i64>(8)?,
                        r.get::<_, String>(9)?,
                        r.get::<_, String>(10)?,
                    ))
                })
                .map_err(|e| BrainError::Storage(e.to_string()))?;
            for r in rows {
                let (id, kind, st, sk, title, content, imp, rev, ac, ca, ua) =
                    r.map_err(|e| BrainError::Storage(e.to_string()))?;
                dst.execute(params![
                    id, kind, st, sk, title, content, imp, rev, ac, ca, ua
                ])
                .map_err(|e| BrainError::Storage(e.to_string()))?;
            }
        }

        // Copy authorized sessions summary
        for s in self.list_sessions(authorized_scope, None, None, 200)? {
            sandbox
                .execute(
                    "INSERT INTO sessions (session_id, first_seq, last_seq, event_count, started_at, ended_at, episode_summary)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        s.session_id,
                        s.first_seq as i64,
                        s.last_seq as i64,
                        s.event_count as i64,
                        s.started_at.to_rfc3339(),
                        s.ended_at.to_rfc3339(),
                        s.episode_summary
                    ],
                )
                .map_err(|e| BrainError::Storage(e.to_string()))?;
        }

        // Copy authorized hot_cache & event_notes
        for c in self.hot_cache_list(authorized_scope, true, 500)? {
            let seqs_j = serde_json::to_string(&c.source_event_seqs)
                .map_err(|e| BrainError::Serialization(e.to_string()))?;
            sandbox
                .execute(
                    "INSERT INTO hot_cache (cache_key, scope_key, value, source_event_seqs_json, access_count, invalidated_at, invalidated_by_seq, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        c.key,
                        c.scope_key,
                        c.value,
                        seqs_j,
                        c.access_count as i64,
                        c.invalidated_at.map(|t| t.to_rfc3339()),
                        c.invalidated_by_seq.map(|v| v as i64),
                        c.updated_at.to_rfc3339()
                    ],
                )
                .map_err(|e| BrainError::Storage(e.to_string()))?;
        }

        for n in self.list_event_notes(authorized_scope, None, None, 500)? {
            sandbox
                .execute(
                    "INSERT INTO event_notes (id, event_seq, event_id, scope_key, note, author, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        n.id,
                        n.event_seq as i64,
                        n.event_id,
                        n.scope_key,
                        n.note,
                        n.author,
                        n.created_at.to_rfc3339()
                    ],
                )
                .map_err(|e| BrainError::Storage(e.to_string()))?;
        }

        // Lock sandbox strictly read-only, apply C-level SQLite limits, authorizer, and
        // progress-handler DoS guard before preparing or executing agent-supplied SQL.
        sandbox
            .execute_batch("PRAGMA query_only = ON;")
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        sandbox
            .set_limit(Limit::SQLITE_LIMIT_LENGTH, 64 * 1024)
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        sandbox
            .set_limit(
                Limit::SQLITE_LIMIT_SQL_LENGTH,
                MAX_SQL_STATEMENT_BYTES as i32,
            )
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        sandbox
            .set_limit(Limit::SQLITE_LIMIT_EXPR_DEPTH, 32)
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        sandbox
            .set_limit(Limit::SQLITE_LIMIT_COMPOUND_SELECT, 16)
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        sandbox
            .set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        sandbox
            .authorizer(Some(|ctx: rusqlite::hooks::AuthContext<'_>| {
                match ctx.action {
                    AuthAction::Select | AuthAction::Read { .. } | AuthAction::Recursive => {
                        Authorization::Allow
                    }
                    AuthAction::Function { function_name } => {
                        let lower = function_name.to_ascii_lowercase();
                        if matches!(
                            lower.as_str(),
                            "load_extension" | "zeroblob" | "randomblob" | "sqlite_source_id"
                        ) {
                            Authorization::Deny
                        } else {
                            Authorization::Allow
                        }
                    }
                    _ => Authorization::Deny,
                }
            }))
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        let ticks = AtomicU64::new(0);
        let started = Instant::now();
        sandbox
            .progress_handler(
                1000,
                Some(move || {
                    let n = ticks.fetch_add(1, Ordering::Relaxed) + 1;
                    n > MAX_SQL_PROGRESS_TICKS || started.elapsed() > MAX_SQL_WALL_TIME
                }),
            )
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        let limit = max_rows.clamp(1, MAX_SQL_RESULT_ROWS);
        let mut stmt = sandbox
            .prepare(sql)
            .map_err(|e| BrainError::Validation(format!("SQL query error: {e}")))?;
        let col_count = stmt.column_count();
        let columns: Vec<String> = (0..col_count)
            .map(|i| stmt.column_name(i).unwrap_or("col").to_string())
            .collect();

        let mut rows_out = Vec::new();
        let mut truncated = false;
        let mut total_bytes = 0usize;
        let mut rows = stmt
            .query([])
            .map_err(|e| BrainError::Validation(format!("SQL execution error: {e}")))?;
        while let Some(row) = rows
            .next()
            .map_err(|e| BrainError::Validation(format!("SQL row error: {e}")))?
        {
            if rows_out.len() >= limit || total_bytes >= MAX_SQL_RESULT_BYTES {
                truncated = true;
                break;
            }
            let mut vals = Vec::with_capacity(col_count);
            for i in 0..col_count {
                let v = match row.get_ref(i) {
                    Ok(ValueRef::Integer(n)) => {
                        total_bytes += 8;
                        Value::from(n)
                    }
                    Ok(ValueRef::Real(f)) => {
                        total_bytes += 8;
                        Value::from(f)
                    }
                    Ok(ValueRef::Text(bytes)) => {
                        let s = String::from_utf8_lossy(bytes);
                        if s.len() > MAX_SQL_CELL_BYTES {
                            let mut end = MAX_SQL_CELL_BYTES;
                            while end > 0 && !s.is_char_boundary(end) {
                                end -= 1;
                            }
                            total_bytes += end;
                            Value::String(format!("{}...[truncated]", &s[..end]))
                        } else {
                            total_bytes += s.len();
                            Value::String(s.into_owned())
                        }
                    }
                    Ok(ValueRef::Blob(bytes)) => {
                        total_bytes += 32;
                        Value::String(format!("<blob {} bytes>", bytes.len()))
                    }
                    Ok(ValueRef::Null) | Err(_) => {
                        total_bytes += 4;
                        Value::Null
                    }
                };
                vals.push(v);
            }
            rows_out.push(vals);
        }

        Ok(SqlQueryResult {
            row_count: rows_out.len(),
            columns,
            rows: rows_out,
            truncated,
        })
    }

    /// Set or update an L0 hot cache entry with provenance references to L2 event sequences.
    pub fn hot_cache_set(
        &self,
        scope: &MemoryScope,
        key: &str,
        value: &str,
        source_event_seqs: Vec<u64>,
    ) -> Result<HotCacheEntry> {
        validate_scope(scope)?;
        let key = key.trim();
        if key.is_empty() || key.len() > 128 {
            return Err(BrainError::Validation(
                "hot cache key must be 1..=128 characters".into(),
            ));
        }
        let clean_value = redact_text(value).redacted;
        if clean_value.trim().is_empty() || clean_value.len() > 2048 {
            return Err(BrainError::Validation(
                "hot cache value must be 1..=2048 characters".into(),
            ));
        }
        let now = Utc::now();
        let scope_key = scope.canonical_key();
        let scope_json =
            serde_json::to_string(scope).map_err(|e| BrainError::Serialization(e.to_string()))?;
        let seqs_json = serde_json::to_string(&source_event_seqs)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;

        self.connection()
            .execute(
                "INSERT INTO hot_cache
                 (cache_key, scope_key, scope_json, value, source_event_seqs_json, access_count, invalidated_at, invalidated_by_seq, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1, NULL, NULL, ?6)
                 ON CONFLICT(cache_key, scope_key) DO UPDATE SET
                   value = excluded.value,
                   source_event_seqs_json = excluded.source_event_seqs_json,
                   access_count = hot_cache.access_count + 1,
                   invalidated_at = NULL,
                   invalidated_by_seq = NULL,
                   updated_at = excluded.updated_at",
                params![key, scope_key, scope_json, clean_value, seqs_json, now.to_rfc3339()],
            )
            .map_err(|e| BrainError::Storage(format!("failed to set hot cache entry: {e}")))?;

        Ok(HotCacheEntry {
            key: key.to_string(),
            scope_key,
            value: clean_value,
            source_event_seqs,
            access_count: 1,
            invalidated_at: None,
            invalidated_by_seq: None,
            updated_at: now,
        })
    }

    /// List L0 hot cache entries in an authorized scope ordered by access frequency & recency.
    pub fn hot_cache_list(
        &self,
        authorized_scope: &MemoryScope,
        include_invalidated: bool,
        limit: usize,
    ) -> Result<Vec<HotCacheEntry>> {
        validate_scope(authorized_scope)?;
        let keys = authorized_scope.authorized_read_keys();
        let ph = placeholders(keys.len());
        let lim = limit.clamp(1, 500) as i64;
        let inv_clause = if include_invalidated {
            ""
        } else {
            " AND invalidated_at IS NULL"
        };
        let mut param_values: Vec<rusqlite::types::Value> = keys
            .iter()
            .cloned()
            .map(rusqlite::types::Value::Text)
            .collect();
        param_values.push(rusqlite::types::Value::Integer(lim));

        let sql = format!(
            "SELECT cache_key, scope_key, value, source_event_seqs_json, access_count,
                    invalidated_at, invalidated_by_seq, updated_at
             FROM hot_cache
             WHERE scope_key IN ({ph}){inv_clause}
             ORDER BY access_count DESC, updated_at DESC
             LIMIT ?{}",
            param_values.len()
        );
        let mut stmt = self
            .connection()
            .prepare(&sql)
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(param_values), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<i64>>(6)?,
                    row.get::<_, String>(7)?,
                ))
            })
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        let mut out = Vec::new();
        for r in rows {
            let (key, scope_key, value, seqs_j, access_count, inv_at, inv_seq, updated_s) =
                r.map_err(|e| BrainError::Storage(e.to_string()))?;
            let source_event_seqs: Vec<u64> = serde_json::from_str(&seqs_j).unwrap_or_default();
            out.push(HotCacheEntry {
                key,
                scope_key,
                value,
                source_event_seqs,
                access_count: access_count.max(0) as u64,
                invalidated_at: inv_at.as_deref().map(parse_ts).transpose()?,
                invalidated_by_seq: inv_seq.map(|v| v.max(0) as u64),
                updated_at: parse_ts(&updated_s)?,
            });
        }
        Ok(out)
    }

    /// Invalidate an L0 hot cache entry when a contradicting L2 event arrives.
    pub fn hot_cache_invalidate(
        &self,
        authorized_scope: &MemoryScope,
        key: &str,
        invalidated_by_seq: Option<u64>,
    ) -> Result<bool> {
        validate_scope(authorized_scope)?;
        let keys = authorized_scope.authorized_read_keys();
        let ph = placeholders(keys.len());
        let mut param_values: Vec<rusqlite::types::Value> = vec![
            rusqlite::types::Value::Text(Utc::now().to_rfc3339()),
            invalidated_by_seq.map_or(rusqlite::types::Value::Null, |v| {
                rusqlite::types::Value::Integer(v as i64)
            }),
            rusqlite::types::Value::Text(key.trim().to_string()),
        ];
        for k in &keys {
            param_values.push(rusqlite::types::Value::Text(k.clone()));
        }
        let sql = format!(
            "UPDATE hot_cache
             SET invalidated_at = ?1, invalidated_by_seq = ?2
             WHERE cache_key = ?3 AND scope_key IN ({ph}) AND invalidated_at IS NULL"
        );
        let changed = self
            .connection()
            .execute(&sql, rusqlite::params_from_iter(param_values))
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        Ok(changed > 0)
    }

    /// Attach a short L1 annotation note to an immutable L2 event sequence in scope.
    pub fn attach_event_note(
        &self,
        authorized_scope: &MemoryScope,
        event_seq: u64,
        note: &str,
        author: &str,
    ) -> Result<EventNote> {
        validate_scope(authorized_scope)?;
        let clean_note = redact_text(note).redacted;
        if clean_note.trim().is_empty() || clean_note.len() > 2048 {
            return Err(BrainError::Validation(
                "event note must be 1..=2048 characters".into(),
            ));
        }

        let found: Option<(String, String, String)> = self
            .connection()
            .query_row(
                "SELECT id, scope_key, scope_json FROM events WHERE rowid = ?1",
                params![event_seq as i64],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        let Some((event_id, scope_key, scope_json)) = found else {
            return Err(BrainError::NotFound(format!("event seq {event_seq}")));
        };
        let event_scope: MemoryScope = serde_json::from_str(&scope_json)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;
        if !authorized_scope.can_read(&event_scope) {
            return Err(BrainError::ScopeDenied(format!(
                "event seq {event_seq} is outside authorized scope"
            )));
        }

        let now = Utc::now();
        let id = format!("note_{}", brain_core::EventId::new().as_str());
        self.connection()
            .execute(
                "INSERT INTO event_notes (id, event_seq, event_id, scope_key, scope_json, note, author, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    id,
                    event_seq as i64,
                    event_id,
                    scope_key,
                    scope_json,
                    clean_note,
                    author,
                    now.to_rfc3339()
                ],
            )
            .map_err(|e| BrainError::Storage(format!("failed to attach event note: {e}")))?;

        Ok(EventNote {
            id,
            event_seq,
            event_id,
            scope_key,
            note: clean_note,
            author: author.to_string(),
            created_at: now,
        })
    }

    /// List L1 event notes across an optional `from_seq..=to_seq` range in the authorized scope.
    pub fn list_event_notes(
        &self,
        authorized_scope: &MemoryScope,
        from_seq: Option<u64>,
        to_seq: Option<u64>,
        limit: usize,
    ) -> Result<Vec<EventNote>> {
        validate_scope(authorized_scope)?;
        let keys = authorized_scope.authorized_read_keys();
        let ph = placeholders(keys.len());
        let lim = limit.clamp(1, 500) as i64;
        let mut param_values: Vec<rusqlite::types::Value> = keys
            .iter()
            .cloned()
            .map(rusqlite::types::Value::Text)
            .collect();
        let mut range_sql = String::new();
        if let Some(f) = from_seq {
            param_values.push(rusqlite::types::Value::Integer(f as i64));
            let _ = write!(range_sql, " AND event_seq >= ?{}", param_values.len());
        }
        if let Some(t) = to_seq {
            param_values.push(rusqlite::types::Value::Integer(t as i64));
            let _ = write!(range_sql, " AND event_seq <= ?{}", param_values.len());
        }
        param_values.push(rusqlite::types::Value::Integer(lim));

        let sql = format!(
            "SELECT id, event_seq, event_id, scope_key, note, author, created_at
             FROM event_notes
             WHERE scope_key IN ({ph}){range_sql}
             ORDER BY event_seq ASC
             LIMIT ?{}",
            param_values.len()
        );
        let mut stmt = self
            .connection()
            .prepare(&sql)
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(param_values), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                ))
            })
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        let mut out = Vec::new();
        for r in rows {
            let (id, seq, event_id, scope_key, note, author, ts_s) =
                r.map_err(|e| BrainError::Storage(e.to_string()))?;
            out.push(EventNote {
                id,
                event_seq: seq.max(0) as u64,
                event_id,
                scope_key,
                note,
                author,
                created_at: parse_ts(&ts_s)?,
            });
        }
        Ok(out)
    }

    /// Upsert an L1 high-scent episode summary pointing to a session's L2 sequence range.
    pub fn upsert_session_episode(
        &self,
        scope: &MemoryScope,
        session_id: &str,
        summary: &str,
    ) -> Result<SessionSummary> {
        validate_scope(scope)?;
        let clean_summary = redact_text(summary).redacted;
        let scope_key = scope.canonical_key();
        let scope_json =
            serde_json::to_string(scope).map_err(|e| BrainError::Serialization(e.to_string()))?;

        let bounds: Option<(i64, i64, i64, String, String)> = self
            .connection()
            .query_row(
                "SELECT MIN(rowid), MAX(rowid), COUNT(*), MIN(timestamp), MAX(timestamp)
                 FROM events
                 WHERE scope_key = ?1 AND COALESCE(session_id, 'unscoped') = ?2",
                params![scope_key, session_id],
                |r| {
                    let cnt: i64 = r.get(2)?;
                    if cnt == 0 {
                        Ok(None)
                    } else {
                        Ok(Some((r.get(0)?, r.get(1)?, cnt, r.get(3)?, r.get(4)?)))
                    }
                },
            )
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        let Some((first_seq, last_seq, count, start_s, end_s)) = bounds else {
            return Err(BrainError::NotFound(format!(
                "no events found for session '{session_id}' in scope"
            )));
        };

        self.connection()
            .execute(
                "INSERT INTO session_episodes
                 (session_id, scope_key, scope_json, summary, first_seq, last_seq, event_count, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(session_id, scope_key) DO UPDATE SET
                   summary = excluded.summary,
                   first_seq = excluded.first_seq,
                   last_seq = excluded.last_seq,
                   event_count = excluded.event_count,
                   updated_at = excluded.updated_at",
                params![
                    session_id,
                    scope_key,
                    scope_json,
                    clean_summary,
                    first_seq,
                    last_seq,
                    count,
                    Utc::now().to_rfc3339()
                ],
            )
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        Ok(SessionSummary {
            session_id: session_id.to_string(),
            first_seq: first_seq.max(0) as u64,
            last_seq: last_seq.max(0) as u64,
            event_count: count.max(0) as u64,
            started_at: parse_ts(&start_s)?,
            ended_at: parse_ts(&end_s)?,
            episode_summary: Some(clean_summary),
        })
    }

    /// Explicitly purge a recorded L2 event and its derived L1 notes, FTS5 row, and referencing
    /// L0 hot-cache entries when a user requests privacy deletion.
    ///
    /// User-requested privacy deletion takes precedence over append-only event retention.
    /// Physical SQLite page/WAL sanitization remains subject to filesystem/SQLite boundaries
    /// documented in `SECURITY.md`.
    pub fn purge_event_scoped(
        &mut self,
        event_seq: u64,
        authorized_scope: &MemoryScope,
    ) -> Result<bool> {
        validate_scope(authorized_scope)?;
        let found: Option<(String, String)> = self
            .connection()
            .query_row(
                "SELECT id, scope_json FROM events WHERE rowid = ?1",
                params![event_seq as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        let Some((event_id, scope_json)) = found else {
            return Ok(false);
        };
        let event_scope: MemoryScope = serde_json::from_str(&scope_json)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;
        if !authorized_scope.can_read(&event_scope) {
            return Err(BrainError::ScopeDenied(format!(
                "event seq {event_seq} is outside authorized scope"
            )));
        }

        // Invalidate any L0 hot-cache entries that cite this event sequence.
        for entry in self.hot_cache_list(authorized_scope, false, 500)? {
            if entry.source_event_seqs.contains(&event_seq) {
                let _ = self.hot_cache_invalidate(authorized_scope, &entry.key, None);
            }
        }

        let conn = self.connection();
        conn.execute(
            "DELETE FROM event_notes WHERE event_id = ?1 OR event_seq = ?2",
            params![event_id, event_seq as i64],
        )
        .map_err(|e| BrainError::Storage(e.to_string()))?;
        conn.execute(
            "DELETE FROM events_fts WHERE event_id = ?1 OR seq = ?2",
            params![event_id, event_seq as i64],
        )
        .map_err(|e| BrainError::Storage(e.to_string()))?;
        conn.execute("DELETE FROM events WHERE id = ?1", params![event_id])
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        Ok(true)
    }
}

fn validate_readonly_sql(sql: &str) -> Result<()> {
    let trimmed = sql.trim();
    if trimmed.is_empty() {
        return Err(BrainError::Validation("SQL query cannot be empty".into()));
    }
    if trimmed.len() > MAX_SQL_STATEMENT_BYTES {
        return Err(BrainError::Validation("SQL query too long".into()));
    }
    // Disallow multi-statement queries (except a single optional trailing semicolon).
    let without_trailing = trimmed.strip_suffix(';').unwrap_or(trimmed);
    if without_trailing.contains(';') {
        return Err(BrainError::Validation(
            "multi-statement SQL queries are forbidden".into(),
        ));
    }
    let upper = without_trailing.to_ascii_uppercase();
    if !(upper.starts_with("SELECT ")
        || upper.starts_with("SELECT\n")
        || upper.starts_with("WITH ")
        || upper.starts_with("WITH\n"))
    {
        return Err(BrainError::Validation(
            "only read-only SELECT / WITH queries are permitted".into(),
        ));
    }
    for forbidden in [
        "INSERT ", "UPDATE ", "DELETE ", "DROP ", "ALTER ", "CREATE ", "REPLACE ", "PRAGMA ",
        "ATTACH ", "DETACH ", "VACUUM",
    ] {
        if upper.contains(forbidden) {
            return Err(BrainError::Validation(format!(
                "forbidden SQL keyword '{}'",
                forbidden.trim()
            )));
        }
    }
    Ok(())
}

fn sanitize_fts_query(raw: &str) -> String {
    let tokens: Vec<String> = raw
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .map(str::trim)
        .filter(|t| t.len() >= 2)
        .take(16)
        .map(|t| format!("\"{}\"", t.replace('"', "")))
        .collect();
    tokens.join(" OR ")
}

fn placeholders(n: usize) -> String {
    vec!["?"; n].join(", ")
}

fn parse_ts(s: &str) -> Result<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&Utc))
        .map_err(|e| BrainError::Storage(format!("invalid timestamp '{s}': {e}")))
}

fn row_to_event_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<EventRecord> {
    let seq: i64 = row.get(0)?;
    let id_s: String = row.get(1)?;
    let kind: String = row.get(2)?;
    let session_id: Option<String> = row.get(3)?;
    let scope_key: String = row.get(4)?;
    let ts_s: String = row.get(5)?;
    let src_j: String = row.get(6)?;
    let payload_j: String = row.get(7)?;
    let id = EventId::parse(id_s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            1,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                e.to_string(),
            )),
        )
    })?;
    let timestamp = DateTime::parse_from_rfc3339(&ts_s)
        .map(|d| d.with_timezone(&Utc))
        .map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e))
        })?;
    let source: Value = serde_json::from_str(&src_j).unwrap_or(Value::Null);
    let payload: Value = serde_json::from_str(&payload_j).unwrap_or(Value::Null);
    Ok(EventRecord {
        seq: seq.max(0) as u64,
        id,
        kind,
        session_id,
        scope_key,
        timestamp,
        source,
        payload,
    })
}
