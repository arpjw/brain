use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::Duration;

use brain_core::{
    BrainError, CURRENT_SCHEMA_VERSION, Checkpoint, CheckpointId, ConflictId, ConflictStatus,
    CreateCheckpointRequest, CreateHandoffRequest, CreateMemoryRequest, EventEnvelope, EventId,
    EventKind, Handoff, HandoffId, Importance, IngestEventRequest, Memory, MemoryConflict,
    MemoryId, MemoryKind, MemoryRevision, MemoryScope, MemoryStatus, ProjectIdentity, Provenance,
    Result, ReviseMemoryRequest, Session, SessionId, SourceKind, content_fingerprint, redact_text,
    scan_suspicious_indicators, validate_checkpoint_request, validate_create_memory,
    validate_revise_memory, validate_scope,
};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::migrations::{current_version, run_migrations};

/// Result of a `remember` operation, distinguishing new records from deterministic duplicates.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RememberOutcome {
    pub memory: Memory,
    pub deduplicated: bool,
    pub redactions_applied: u32,
}

/// Result of ingesting a normalized event.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IngestOutcome {
    pub event: EventEnvelope,
    pub duplicate: bool,
    pub extracted_memories: Vec<MemoryId>,
}

/// Summary statistics for `brain status`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusSummary {
    pub database_path: Option<PathBuf>,
    pub schema_version: u32,
    pub total_memories: u64,
    pub current_memories: u64,
    pub historical_memories: u64,
    pub by_kind: BTreeMap<String, u64>,
    pub checkpoints: u64,
    pub handoffs: u64,
    pub open_conflicts: u64,
    pub events: u64,
    pub database_bytes: Option<u64>,
}

/// Access statistics keyed by memory ID: `(access_count, last_accessed_at)`.
pub type AccessStatsMap = HashMap<MemoryId, (u64, Option<DateTime<Utc>>)>;

/// Result of running a retention/expiration sweep.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SweepReport {
    pub expired_valid_until: u64,
    pub expired_working_ttl: u64,
    pub total_expired: u64,
}

/// Directed semantic/decision link between two memories.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MemoryLink {
    pub from_id: MemoryId,
    pub to_id: MemoryId,
    pub relation: String,
    pub created_at: DateTime<Utc>,
}

/// Diagnostic report for `brain doctor`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorReport {
    pub ok: bool,
    pub integrity_check: String,
    pub journal_mode: String,
    pub foreign_keys: bool,
    pub schema_version: u32,
    pub current_memories_count: u64,
    pub fts_entries_count: u64,
    pub fts_in_sync: bool,
    pub notes: Vec<String>,
}

/// SQL predicate matching [`Memory::is_current_at`] for the present moment.
///
/// The timestamp is a subquery so SQLite computes it once per query instead of once per row.
/// Column names are unambiguous in every query that joins `memories`, so no alias is needed.
pub const CURRENT_MEMORY_SQL: &str = "(status IN ('proposed', 'active', 'verified', 'disputed') AND (valid_until IS NULL OR valid_until > (SELECT strftime('%Y-%m-%dT%H:%M:%f+00:00', 'now'))))";

/// Local SQLite-backed memory store.
pub struct BrainStore {
    conn: Connection,
    db_path: Option<PathBuf>,
    redact_secrets: bool,
}

impl BrainStore {
    /// Open or create a persistent SQLite database at `path` with WAL mode and migrations applied.
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_with_options(path, 5000, true)
    }

    /// Open a persistent SQLite database with explicit busy timeout and redaction policy.
    pub fn open_with_options(
        path: &Path,
        busy_timeout_ms: u32,
        redact_secrets: bool,
    ) -> Result<Self> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            create_private_dir(parent)?;
        }
        restrict_database_files(path)?;
        let mut conn = Connection::open(path)
            .map_err(|e| BrainError::Storage(format!("failed to open {}: {e}", path.display())))?;
        configure_connection(&mut conn, busy_timeout_ms, true)?;
        run_migrations(&mut conn)?;
        Ok(Self {
            conn,
            db_path: Some(path.to_path_buf()),
            redact_secrets,
        })
    }

    /// Open an isolated in-memory SQLite database (useful for tests and benchmarks).
    pub fn open_in_memory() -> Result<Self> {
        let mut conn = Connection::open_in_memory()
            .map_err(|e| BrainError::Storage(format!("failed to open in-memory db: {e}")))?;
        configure_connection(&mut conn, 5000, false)?;
        run_migrations(&mut conn)?;
        Ok(Self {
            conn,
            db_path: None,
            redact_secrets: true,
        })
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    pub(crate) fn connection_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    pub fn database_path(&self) -> Option<&Path> {
        self.db_path.as_deref()
    }

    /// Record or update detected project metadata.
    pub fn upsert_project(&self, identity: &ProjectIdentity) -> Result<()> {
        let json = serde_json::to_string(identity)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;
        self.conn
            .execute(
                "INSERT INTO projects (repository_id, identity_json, last_seen_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(repository_id) DO UPDATE SET
                   identity_json = excluded.identity_json,
                   last_seen_at = excluded.last_seen_at",
                params![
                    identity.repository_id.as_str(),
                    json,
                    Utc::now().to_rfc3339()
                ],
            )
            .map_err(|e| BrainError::Storage(format!("failed to upsert project: {e}")))?;
        Ok(())
    }

    /// Validate, redact secrets, deduplicate, and transactionally persist a memory record.
    ///
    /// A superseded memory must be visible from the new record's scope or belong to the same
    /// repository. Callers with a wider authorized scope use [`Self::remember_authorized`].
    pub fn remember(&mut self, req: CreateMemoryRequest) -> Result<RememberOutcome> {
        self.remember_inner(req, None)
    }

    /// Like [`Self::remember`], but authorizes `supersedes` against the caller's scope.
    pub fn remember_authorized(
        &mut self,
        req: CreateMemoryRequest,
        authorized_scope: &MemoryScope,
    ) -> Result<RememberOutcome> {
        self.remember_inner(req, Some(authorized_scope))
    }

    fn remember_inner(
        &mut self,
        req: CreateMemoryRequest,
        authorized_scope: Option<&MemoryScope>,
    ) -> Result<RememberOutcome> {
        validate_create_memory(&req)?;

        let (content, mut total_redactions) = if self.redact_secrets {
            let res = redact_text(&req.content);
            (res.redacted, res.total_redactions)
        } else {
            (req.content.clone(), 0)
        };

        let title = req.title.map(|t| {
            if self.redact_secrets {
                let res = redact_text(&t);
                total_redactions = total_redactions.saturating_add(res.total_redactions);
                res.redacted
            } else {
                t
            }
        });

        let suspicious_flags = scan_suspicious_indicators(&content);
        let content_hash = content_fingerprint(req.kind, &req.scope, &content);
        let scope_key = req.scope.canonical_key();

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| BrainError::Storage(format!("failed to start transaction: {e}")))?;

        // Deterministic deduplication within the same scope for current memories.
        if req.supersedes.is_none() {
            let existing_id: Option<String> = tx
                .query_row(
                    &format!(
                        "SELECT id FROM memories
                         WHERE scope_key = ?1 AND content_hash = ?2 AND {CURRENT_MEMORY_SQL}
                         LIMIT 1"
                    ),
                    params![&scope_key, &content_hash],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| BrainError::Storage(format!("dedup lookup failed: {e}")))?;

            if let Some(id_str) = existing_id {
                let mem = fetch_memory_tx(&tx, &id_str)?;
                tx.commit()
                    .map_err(|e| BrainError::Storage(e.to_string()))?;
                return Ok(RememberOutcome {
                    memory: mem,
                    deduplicated: true,
                    redactions_applied: total_redactions,
                });
            }
        }

        let now = Utc::now();
        let id = MemoryId::new();
        let status = req.status.unwrap_or(match req.provenance.source_kind {
            SourceKind::UserDeclared => MemoryStatus::Verified,
            SourceKind::ToolObserved | SourceKind::HookIngested => MemoryStatus::Active,
            SourceKind::AgentInferred | SourceKind::Imported => MemoryStatus::Proposed,
        });

        let memory = Memory {
            id: id.clone(),
            schema_version: CURRENT_SCHEMA_VERSION,
            kind: req.kind,
            scope: req.scope,
            title,
            content,
            content_hash,
            status,
            provenance: req.provenance,
            evidence: req.evidence,
            tags: req.tags,
            importance: req.importance,
            confidence: req.confidence,
            redaction_count: total_redactions,
            suspicious_flags,
            created_at: now,
            updated_at: now,
            valid_from: req.valid_from,
            valid_until: req.valid_until,
            revision: 1,
            supersedes: req.supersedes.clone(),
            superseded_by: None,
        };

        // If this memory supersedes an older one, mark the older memory superseded and remove it from FTS.
        if let Some(old_id) = &req.supersedes {
            let old_mem = fetch_memory_tx(&tx, old_id.as_str()).map_err(|_| {
                BrainError::NotFound(format!("superseded memory '{old_id}' not found"))
            })?;
            let allowed = authorized_scope.map_or_else(
                || {
                    memory.scope.can_read(&old_mem.scope)
                        || (memory.scope.repository_id().is_some()
                            && memory.scope.repository_id() == old_mem.scope.repository_id())
                },
                |scope| scope.can_read(&old_mem.scope),
            );
            if !allowed {
                return Err(BrainError::ScopeDenied(format!(
                    "memory '{old_id}' in scope '{}' cannot be superseded from scope '{}'",
                    old_mem.scope.canonical_key(),
                    authorized_scope.unwrap_or(&memory.scope).canonical_key()
                )));
            }
            if !old_mem.status.can_transition_to(MemoryStatus::Superseded) {
                return Err(BrainError::InvalidStateTransition {
                    from: old_mem.status.to_string(),
                    to: MemoryStatus::Superseded.to_string(),
                });
            }
            let next_rev = old_mem.revision + 1;
            tx.execute(
                "UPDATE memories
                 SET status = 'superseded', superseded_by = ?1, updated_at = ?2, revision = ?3
                 WHERE id = ?4",
                params![
                    id.as_str(),
                    now.to_rfc3339(),
                    next_rev as i64,
                    old_id.as_str()
                ],
            )
            .map_err(|e| BrainError::Storage(format!("failed to supersede memory: {e}")))?;

            tx.execute(
                "DELETE FROM memories_fts WHERE memory_id = ?1",
                params![old_id.as_str()],
            )
            .map_err(|e| BrainError::Storage(format!("failed to update FTS on supersede: {e}")))?;

            tx.execute(
                "DELETE FROM memory_embeddings WHERE memory_id = ?1",
                params![old_id.as_str()],
            )
            .map_err(|e| {
                BrainError::Storage(format!("failed to drop superseded embedding: {e}"))
            })?;

            tx.execute(
                "INSERT INTO memory_revisions (memory_id, revision, title, content, status, reason, recorded_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    old_id.as_str(),
                    next_rev as i64,
                    old_mem.title,
                    old_mem.content,
                    MemoryStatus::Superseded.as_str(),
                    format!("superseded by {id}"),
                    now.to_rfc3339()
                ],
            )
            .map_err(|e| BrainError::Storage(format!("failed to log supersede revision: {e}")))?;
        }

        insert_memory_tx(&tx, &memory)?;
        tx.commit()
            .map_err(|e| BrainError::Storage(format!("failed to commit memory: {e}")))?;

        Ok(RememberOutcome {
            memory,
            deduplicated: false,
            redactions_applied: total_redactions,
        })
    }

    /// Retrieve a memory by ID without scope filtering (internal/admin use).
    pub fn get_memory(&self, id: &MemoryId) -> Result<Memory> {
        fetch_memory_conn(&self.conn, id.as_str())
    }

    /// Retrieve a memory by ID enforcing hard scope authorization.
    pub fn get_memory_scoped(
        &self,
        id: &MemoryId,
        authorized_scope: &MemoryScope,
    ) -> Result<Memory> {
        let mem = self.get_memory(id)?;
        if !authorized_scope.can_read(&mem.scope) {
            return Err(BrainError::ScopeDenied(format!(
                "scope '{}' is not authorized to read memory in scope '{}'",
                authorized_scope.canonical_key(),
                mem.scope.canonical_key()
            )));
        }
        Ok(mem)
    }

    /// Revise an existing memory with optimistic concurrency control and immutable revision logging.
    pub fn revise_memory(&mut self, req: ReviseMemoryRequest) -> Result<Memory> {
        validate_revise_memory(&req)?;

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| BrainError::Storage(format!("failed to start revision tx: {e}")))?;

        let mut mem = fetch_memory_tx(&tx, req.memory_id.as_str())?;

        if let Some(expected) = req.expected_revision
            && mem.revision != expected
        {
            return Err(BrainError::RevisionConflict {
                id: mem.id.to_string(),
                expected,
                actual: mem.revision,
            });
        }

        if let Some(target_status) = req.status {
            if !mem.status.can_transition_to(target_status) {
                return Err(BrainError::InvalidStateTransition {
                    from: mem.status.to_string(),
                    to: target_status.to_string(),
                });
            }
            mem.status = target_status;
        }

        if let Some(new_title) = req.title {
            if self.redact_secrets {
                let res = redact_text(&new_title);
                mem.redaction_count = mem.redaction_count.saturating_add(res.total_redactions);
                mem.title = Some(res.redacted);
            } else {
                mem.title = Some(new_title);
            }
        }

        if let Some(new_content) = req.content {
            if self.redact_secrets {
                let res = redact_text(&new_content);
                mem.redaction_count = mem.redaction_count.saturating_add(res.total_redactions);
                mem.content = res.redacted;
            } else {
                mem.content = new_content;
            }
            mem.content_hash = content_fingerprint(mem.kind, &mem.scope, &mem.content);
            mem.suspicious_flags = scan_suspicious_indicators(&mem.content);
        }

        if let Some(new_tags) = req.tags {
            mem.tags = new_tags;
        }
        if let Some(new_imp) = req.importance {
            mem.importance = new_imp;
        }

        let now = Utc::now();
        mem.revision += 1;
        mem.updated_at = now;

        let tags_json = serde_json::to_string(&mem.tags)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;
        let flags_json = serde_json::to_string(&mem.suspicious_flags)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;

        tx.execute(
            "UPDATE memories
             SET title = ?1, content = ?2, content_hash = ?3, status = ?4,
                 tags_json = ?5, importance = ?6, redaction_count = ?7,
                 suspicious_flags_json = ?8, updated_at = ?9, revision = ?10
             WHERE id = ?11",
            params![
                mem.title,
                mem.content,
                mem.content_hash,
                mem.status.as_str(),
                tags_json,
                mem.importance.as_str(),
                mem.redaction_count,
                flags_json,
                mem.updated_at.to_rfc3339(),
                mem.revision as i64,
                mem.id.as_str(),
            ],
        )
        .map_err(|e| BrainError::Storage(format!("failed to update memory: {e}")))?;

        tx.execute(
            "DELETE FROM memories_fts WHERE memory_id = ?1",
            params![mem.id.as_str()],
        )
        .map_err(|e| BrainError::Storage(format!("failed to clear FTS row: {e}")))?;

        // Invalidate any stale derived embeddings when a memory is revised.
        tx.execute(
            "DELETE FROM memory_embeddings WHERE memory_id = ?1",
            params![mem.id.as_str()],
        )
        .map_err(|e| BrainError::Storage(format!("failed to invalidate stale embedding: {e}")))?;

        if mem.status.is_current() {
            insert_fts_tx(&tx, &mem)?;
        }

        tx.execute(
            "INSERT INTO memory_revisions (memory_id, revision, title, content, status, reason, recorded_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                mem.id.as_str(),
                mem.revision as i64,
                mem.title,
                mem.content,
                mem.status.as_str(),
                req.reason,
                now.to_rfc3339(),
            ],
        )
        .map_err(|e| BrainError::Storage(format!("failed to insert revision: {e}")))?;

        tx.commit()
            .map_err(|e| BrainError::Storage(format!("failed to commit revision: {e}")))?;

        Ok(mem)
    }

    /// Forget a memory either logically (`retracted`, preserving audit history) or physically (`purge = true`).
    ///
    /// Both modes immediately remove the memory from the FTS5 search index.
    pub fn forget_memory(
        &mut self,
        id: &MemoryId,
        authorized_scope: &MemoryScope,
        purge: bool,
        reason: Option<&str>,
    ) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| BrainError::Storage(format!("failed to start forget tx: {e}")))?;

        let mem = fetch_memory_tx(&tx, id.as_str())?;
        if !authorized_scope.can_read(&mem.scope) {
            return Err(BrainError::ScopeDenied(format!(
                "scope '{}' cannot delete memory in scope '{}'",
                authorized_scope.canonical_key(),
                mem.scope.canonical_key()
            )));
        }

        tx.execute(
            "DELETE FROM memories_fts WHERE memory_id = ?1",
            params![id.as_str()],
        )
        .map_err(|e| BrainError::Storage(format!("failed to remove FTS entry: {e}")))?;

        // Ensure retracted or purged memories cannot resurface via derived vector storage.
        tx.execute(
            "DELETE FROM memory_embeddings WHERE memory_id = ?1",
            params![id.as_str()],
        )
        .map_err(|e| BrainError::Storage(format!("failed to remove embedding entry: {e}")))?;

        if purge {
            tx.execute("DELETE FROM memories WHERE id = ?1", params![id.as_str()])
                .map_err(|e| BrainError::Storage(format!("failed to purge memory: {e}")))?;
        } else {
            let now = Utc::now();
            let next_rev = mem.revision + 1;
            tx.execute(
                "UPDATE memories SET status = 'retracted', updated_at = ?1, revision = ?2 WHERE id = ?3",
                params![now.to_rfc3339(), next_rev as i64, id.as_str()],
            )
            .map_err(|e| BrainError::Storage(format!("failed to retract memory: {e}")))?;

            tx.execute(
                "INSERT INTO memory_revisions (memory_id, revision, title, content, status, reason, recorded_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    id.as_str(),
                    next_rev as i64,
                    mem.title,
                    mem.content,
                    MemoryStatus::Retracted.as_str(),
                    reason.unwrap_or("retracted"),
                    now.to_rfc3339(),
                ],
            )
            .map_err(|e| BrainError::Storage(format!("failed to record retract revision: {e}")))?;
        }

        tx.commit()
            .map_err(|e| BrainError::Storage(format!("failed to commit forget: {e}")))?;
        Ok(())
    }

    /// Record that a memory was re-checked at `commit`, resetting its Git staleness baseline.
    pub fn set_provenance_commit(&self, id: &MemoryId, commit: &str) -> Result<()> {
        self.conn
            .execute(
                "UPDATE memories SET provenance_json = json_set(provenance_json, '$.commit', ?1)
                 WHERE id = ?2",
                params![commit, id.as_str()],
            )
            .map_err(|e| BrainError::Storage(format!("failed to update commit baseline: {e}")))?;
        Ok(())
    }

    /// Return the full revision history for a memory.
    pub fn memory_history(&self, id: &MemoryId) -> Result<Vec<MemoryRevision>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT memory_id, revision, title, content, status, reason, recorded_at
                 FROM memory_revisions
                 WHERE memory_id = ?1
                 ORDER BY revision ASC",
            )
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        let rows = stmt
            .query_map(params![id.as_str()], |row| {
                let mem_id: String = row.get(0)?;
                let revision: i64 = row.get(1)?;
                let title: Option<String> = row.get(2)?;
                let content: String = row.get(3)?;
                let status_str: String = row.get(4)?;
                let reason: Option<String> = row.get(5)?;
                let recorded_str: String = row.get(6)?;
                Ok((
                    mem_id,
                    revision as u64,
                    title,
                    content,
                    status_str,
                    reason,
                    recorded_str,
                ))
            })
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        let mut out = Vec::new();
        for row in rows {
            let (mem_id, revision, title, content, status_str, reason, recorded_str) =
                row.map_err(|e| BrainError::Storage(e.to_string()))?;
            out.push(MemoryRevision {
                memory_id: MemoryId::parse(mem_id)?,
                revision,
                title,
                content,
                status: status_str.parse()?,
                reason,
                recorded_at: parse_ts(&recorded_str)?,
            });
        }
        Ok(out)
    }

    /// List memories visible from `authorized_scope` ordered by most recently updated.
    pub fn list_memories(
        &self,
        authorized_scope: &MemoryScope,
        include_historical: bool,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<Memory>> {
        let keys = authorized_scope.authorized_read_keys();
        let placeholders = placeholders_for(keys.len());
        let status_clause = if include_historical {
            String::new()
        } else {
            format!(" AND {CURRENT_MEMORY_SQL}")
        };
        let sql = format!(
            "SELECT {MEMORY_COLUMNS}
             FROM memories
             WHERE scope_key IN ({placeholders}){status_clause}
             ORDER BY updated_at DESC
             LIMIT ? OFFSET ?"
        );

        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        let mut bind_values: Vec<rusqlite::types::Value> =
            keys.into_iter().map(rusqlite::types::Value::Text).collect();
        bind_values.push(rusqlite::types::Value::Integer(limit as i64));
        bind_values.push(rusqlite::types::Value::Integer(offset as i64));

        let rows = stmt
            .query_map(rusqlite::params_from_iter(bind_values), row_to_memory)
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| BrainError::Storage(e.to_string()))??);
        }
        Ok(out)
    }

    /// Explicitly record a contradiction between two memories instead of silently overwriting.
    pub fn record_conflict(
        &mut self,
        memory_a: &MemoryId,
        memory_b: &MemoryId,
        description: impl Into<String>,
    ) -> Result<MemoryConflict> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let mem_a = fetch_memory_tx(&tx, memory_a.as_str())?;
        let _mem_b = fetch_memory_tx(&tx, memory_b.as_str())?;

        let conflict = MemoryConflict {
            id: ConflictId::new(),
            memory_a: memory_a.clone(),
            memory_b: memory_b.clone(),
            scope: mem_a.scope.clone(),
            description: description.into(),
            status: ConflictStatus::Open,
            created_at: Utc::now(),
            resolved_at: None,
        };

        let scope_json = serde_json::to_string(&conflict.scope)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;

        tx.execute(
            "INSERT INTO memory_conflicts
             (id, memory_a, memory_b, scope_key, scope_json, description, status, created_at, resolved_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL)",
            params![
                conflict.id.as_str(),
                conflict.memory_a.as_str(),
                conflict.memory_b.as_str(),
                conflict.scope.canonical_key(),
                scope_json,
                conflict.description,
                conflict.status.as_str(),
                conflict.created_at.to_rfc3339(),
            ],
        )
        .map_err(|e| BrainError::Storage(format!("failed to insert conflict: {e}")))?;

        // Mark both memories disputed if currently active/proposed/verified.
        for mid in [memory_a, memory_b] {
            tx.execute(
                "UPDATE memories SET status = 'disputed', updated_at = ?1
                 WHERE id = ?2 AND status IN ('proposed', 'active', 'verified')",
                params![conflict.created_at.to_rfc3339(), mid.as_str()],
            )
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        }

        tx.commit()
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        Ok(conflict)
    }

    /// List recorded conflicts visible in `authorized_scope`.
    pub fn list_conflicts(
        &self,
        authorized_scope: &MemoryScope,
        open_only: bool,
    ) -> Result<Vec<MemoryConflict>> {
        let keys = authorized_scope.authorized_read_keys();
        let placeholders = placeholders_for(keys.len());
        let status_clause = if open_only {
            " AND status = 'open'"
        } else {
            ""
        };
        let sql = format!(
            "SELECT id, memory_a, memory_b, scope_json, description, status, created_at, resolved_at
             FROM memory_conflicts
             WHERE scope_key IN ({placeholders}){status_clause}
             ORDER BY created_at DESC"
        );
        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        let bind_values: Vec<rusqlite::types::Value> =
            keys.into_iter().map(rusqlite::types::Value::Text).collect();

        let rows = stmt
            .query_map(rusqlite::params_from_iter(bind_values), |row| {
                let id: String = row.get(0)?;
                let a: String = row.get(1)?;
                let b: String = row.get(2)?;
                let scope_json: String = row.get(3)?;
                let description: String = row.get(4)?;
                let status: String = row.get(5)?;
                let created_at: String = row.get(6)?;
                let resolved_at: Option<String> = row.get(7)?;
                Ok((
                    id,
                    a,
                    b,
                    scope_json,
                    description,
                    status,
                    created_at,
                    resolved_at,
                ))
            })
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        let mut out = Vec::new();
        for row in rows {
            let (id, a, b, scope_json, description, status, created_at, resolved_at) =
                row.map_err(|e| BrainError::Storage(e.to_string()))?;
            let parsed_status = match status.as_str() {
                "open" => ConflictStatus::Open,
                "resolved" => ConflictStatus::Resolved,
                "dismissed" => ConflictStatus::Dismissed,
                other => {
                    return Err(BrainError::Storage(format!(
                        "invalid conflict status '{other}'"
                    )));
                }
            };
            out.push(MemoryConflict {
                id: ConflictId::parse(id)?,
                memory_a: MemoryId::parse(a)?,
                memory_b: MemoryId::parse(b)?,
                scope: serde_json::from_str(&scope_json)
                    .map_err(|e| BrainError::Serialization(e.to_string()))?,
                description,
                status: parsed_status,
                created_at: parse_ts(&created_at)?,
                resolved_at: resolved_at.as_deref().map(parse_ts).transpose()?,
            });
        }
        Ok(out)
    }

    pub fn resolve_conflict(&self, id: &ConflictId, status: ConflictStatus) -> Result<()> {
        let updated = self
            .conn
            .execute(
                "UPDATE memory_conflicts SET status = ?1, resolved_at = ?2 WHERE id = ?3",
                params![status.as_str(), Utc::now().to_rfc3339(), id.as_str()],
            )
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        if updated == 0 {
            return Err(BrainError::NotFound(format!("conflict '{id}' not found")));
        }
        Ok(())
    }

    /// Resolve or dismiss a conflict only if it belongs to an authorized scope.
    pub fn resolve_conflict_scoped(
        &self,
        id: &ConflictId,
        authorized_scope: &MemoryScope,
        status: ConflictStatus,
    ) -> Result<()> {
        let scope_json: String = self
            .conn
            .query_row(
                "SELECT scope_json FROM memory_conflicts WHERE id = ?1",
                params![id.as_str()],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| BrainError::Storage(e.to_string()))?
            .ok_or_else(|| BrainError::NotFound(format!("conflict '{id}' not found")))?;
        let conflict_scope: MemoryScope = serde_json::from_str(&scope_json)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;
        if !authorized_scope.can_read(&conflict_scope) {
            return Err(BrainError::ScopeDenied(format!(
                "scope '{}' cannot modify conflict in scope '{}'",
                authorized_scope.canonical_key(),
                conflict_scope.canonical_key()
            )));
        }
        self.resolve_conflict(id, status)
    }

    /// Detect existing current memories in the same scope & kind that may contradict `candidate`
    /// (shared title or high keyword overlap with negation/replacement signals).
    pub fn detect_contradiction_candidates(&self, candidate: &Memory) -> Result<Vec<MemoryId>> {
        if !matches!(
            candidate.kind,
            MemoryKind::Decision | MemoryKind::Semantic | MemoryKind::Preference
        ) {
            return Ok(Vec::new());
        }
        let existing = self.list_memories(&candidate.scope, false, 200, 0)?;
        let cand_tokens = keyword_set(&candidate.content);
        let mut matches = Vec::new();
        for other in existing {
            if other.id == candidate.id || other.kind != candidate.kind {
                continue;
            }
            if candidate.supersedes.as_ref() == Some(&other.id) {
                continue;
            }
            let same_title = match (&candidate.title, &other.title) {
                (Some(a), Some(b)) => {
                    a.trim().eq_ignore_ascii_case(b.trim()) && !a.trim().is_empty()
                }
                _ => false,
            };
            let other_tokens = keyword_set(&other.content);
            let overlap = cand_tokens.intersection(&other_tokens).count();
            let min_len = cand_tokens.len().min(other_tokens.len()).max(1);
            let jaccard_like = overlap as f64 / min_len as f64;
            let has_negation_delta =
                has_negation(&candidate.content) != has_negation(&other.content);
            if same_title || (overlap >= 3 && jaccard_like >= 0.45 && has_negation_delta) {
                matches.push(other.id);
            }
        }
        Ok(matches)
    }

    /// Expire overdue memories across the **entire database** (daemon and admin maintenance only).
    ///
    /// Agent- and project-facing callers must use [`Self::sweep_expired_scoped`].
    pub fn sweep_expired(&mut self, working_ttl_hours: u64) -> Result<SweepReport> {
        self.sweep_inner(None, working_ttl_hours)
    }

    /// Expire overdue memories visible from `authorized_scope`, never touching other projects.
    pub fn sweep_expired_scoped(
        &mut self,
        authorized_scope: &MemoryScope,
        working_ttl_hours: u64,
    ) -> Result<SweepReport> {
        self.sweep_inner(Some(authorized_scope), working_ttl_hours)
    }

    fn sweep_inner(
        &mut self,
        authorized_scope: Option<&MemoryScope>,
        working_ttl_hours: u64,
    ) -> Result<SweepReport> {
        // Keeps the date arithmetic below in range for any caller-supplied value.
        const MAX_TTL_HOURS: u64 = 24 * 365 * 100;
        let working_ttl_hours = working_ttl_hours.min(MAX_TTL_HOURS);
        let scope_keys =
            serde_json::to_string(&authorized_scope.map(MemoryScope::authorized_read_keys))
                .map_err(|e| BrainError::Serialization(e.to_string()))?;
        let in_scope = "(?2 = 'null' OR scope_key IN (SELECT value FROM json_each(?2)))";
        let now = Utc::now();
        let now_s = now.to_rfc3339();
        let working_cutoff = (now
            - chrono::Duration::hours(i64::try_from(working_ttl_hours).unwrap_or(168)))
        .to_rfc3339();

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| BrainError::Storage(format!("failed to start sweep tx: {e}")))?;

        let expired_valid_until_ids: Vec<String> = {
            let mut stmt = tx
                .prepare(&format!(
                    "SELECT id FROM memories
                     WHERE status IN ('proposed','active','verified','disputed')
                       AND valid_until IS NOT NULL
                       AND valid_until <= ?1
                       AND {in_scope}"
                ))
                .map_err(|e| BrainError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map(params![&now_s, &scope_keys], |r| r.get::<_, String>(0))
                .map_err(|e| BrainError::Storage(e.to_string()))?;
            let mut ids = Vec::new();
            for row in rows {
                ids.push(row.map_err(|e| BrainError::Storage(e.to_string()))?);
            }
            ids
        };

        let expired_working_ids: Vec<String> = if working_ttl_hours > 0 {
            let mut stmt = tx
                .prepare(&format!(
                    "SELECT id FROM memories
                     WHERE status IN ('proposed','active','verified','disputed')
                       AND kind = 'working'
                       AND updated_at <= ?1
                       AND {in_scope}"
                ))
                .map_err(|e| BrainError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map(params![&working_cutoff, &scope_keys], |r| {
                    r.get::<_, String>(0)
                })
                .map_err(|e| BrainError::Storage(e.to_string()))?;
            let mut ids = Vec::new();
            for row in rows {
                let id = row.map_err(|e| BrainError::Storage(e.to_string()))?;
                if !expired_valid_until_ids.contains(&id) {
                    ids.push(id);
                }
            }
            ids
        } else {
            Vec::new()
        };

        for id in expired_valid_until_ids
            .iter()
            .chain(expired_working_ids.iter())
        {
            let mem = fetch_memory_tx(&tx, id)?;
            let next_rev = mem.revision + 1;
            tx.execute(
                "UPDATE memories SET status = 'expired', updated_at = ?1, revision = ?2 WHERE id = ?3",
                params![&now_s, next_rev as i64, id],
            )
            .map_err(|e| BrainError::Storage(e.to_string()))?;
            tx.execute("DELETE FROM memories_fts WHERE memory_id = ?1", params![id])
                .map_err(|e| BrainError::Storage(e.to_string()))?;
            tx.execute(
                "INSERT INTO memory_revisions (memory_id, revision, title, content, status, reason, recorded_at)
                 VALUES (?1, ?2, ?3, ?4, 'expired', 'retention sweep', ?5)",
                params![id, next_rev as i64, mem.title, mem.content, &now_s],
            )
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        }

        tx.commit()
            .map_err(|e| BrainError::Storage(format!("failed to commit sweep: {e}")))?;

        let expired_valid_until = expired_valid_until_ids.len() as u64;
        let expired_working_ttl = expired_working_ids.len() as u64;
        Ok(SweepReport {
            expired_valid_until,
            expired_working_ttl,
            total_expired: expired_valid_until + expired_working_ttl,
        })
    }

    /// Rebuild the FTS5 index from all current memories inside an atomic transaction.
    pub fn repair_fts(&mut self) -> Result<u64> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| BrainError::Storage(format!("failed to start repair tx: {e}")))?;
        tx.execute("DELETE FROM memories_fts", [])
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let mut stmt = tx
            .prepare(&format!(
                "SELECT {MEMORY_COLUMNS} FROM memories
                 WHERE status IN ('proposed','active','verified','disputed')"
            ))
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], row_to_memory)
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let mut memories = Vec::new();
        for row in rows {
            memories.push(row.map_err(|e| BrainError::Storage(e.to_string()))??);
        }
        drop(stmt);

        let mut indexed = 0u64;
        for mem in &memories {
            tx.execute(
                "INSERT INTO memories_fts (memory_id, scope_key, title, content, tags)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    mem.id.as_str(),
                    mem.scope.canonical_key(),
                    mem.title.as_deref().unwrap_or(""),
                    mem.content,
                    mem.tags.join(" "),
                ],
            )
            .map_err(|e| BrainError::Storage(e.to_string()))?;
            indexed += 1;
        }
        tx.commit()
            .map_err(|e| BrainError::Storage(format!("failed to commit FTS repair: {e}")))?;
        Ok(indexed)
    }

    /// Increment access count and last_accessed_at for retrieved memories.
    pub fn record_access(&self, memory_ids: &[MemoryId]) -> Result<()> {
        if memory_ids.is_empty() {
            return Ok(());
        }
        let now = Utc::now().to_rfc3339();
        for id in memory_ids {
            self.conn
                .execute(
                    "UPDATE memories SET access_count = access_count + 1, last_accessed_at = ?1 WHERE id = ?2",
                    params![&now, id.as_str()],
                )
                .map_err(|e| BrainError::Storage(e.to_string()))?;
        }
        Ok(())
    }

    /// Fetch `(access_count, last_accessed_at)` for a set of memory IDs.
    pub fn get_access_stats(&self, memory_ids: &[MemoryId]) -> Result<AccessStatsMap> {
        let mut out = HashMap::new();
        if memory_ids.is_empty() {
            return Ok(out);
        }
        let ph = placeholders_for(memory_ids.len());
        let sql =
            format!("SELECT id, access_count, last_accessed_at FROM memories WHERE id IN ({ph})");
        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(
                rusqlite::params_from_iter(memory_ids.iter().map(MemoryId::as_str)),
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        for row in rows {
            let (id_s, cnt, ts_s) = row.map_err(|e| BrainError::Storage(e.to_string()))?;
            let ts = ts_s.as_deref().map(parse_ts).transpose()?;
            out.insert(MemoryId::parse(id_s)?, (cnt.max(0) as u64, ts));
        }
        Ok(out)
    }

    /// Store or update a local embedding vector for a memory.
    pub fn upsert_embedding(
        &self,
        memory_id: &MemoryId,
        model: &str,
        vector: &[f32],
    ) -> Result<()> {
        let mut blob = Vec::with_capacity(vector.len() * 4);
        for &v in vector {
            blob.extend_from_slice(&v.to_le_bytes());
        }
        self.conn
            .execute(
                "INSERT INTO memory_embeddings (memory_id, model, dimensions, vector_blob, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(memory_id) DO UPDATE SET
                   model = excluded.model,
                   dimensions = excluded.dimensions,
                   vector_blob = excluded.vector_blob,
                   updated_at = excluded.updated_at",
                params![
                    memory_id.as_str(),
                    model,
                    vector.len() as i64,
                    blob,
                    Utc::now().to_rfc3339()
                ],
            )
            .map_err(|e| BrainError::Storage(format!("failed to upsert embedding: {e}")))?;
        Ok(())
    }

    /// List all embeddings for current memories in an authorized scope for a given model.
    pub fn list_embeddings_scoped(
        &self,
        authorized_scope: &MemoryScope,
        model: &str,
    ) -> Result<Vec<(MemoryId, Vec<f32>)>> {
        let keys = authorized_scope.authorized_read_keys();
        let ph = placeholders_for(keys.len());
        let sql = format!(
            "SELECT e.memory_id, e.vector_blob
             FROM memory_embeddings e
             JOIN memories m ON m.id = e.memory_id
             WHERE m.scope_key IN ({ph})
               AND {CURRENT_MEMORY_SQL}
               AND e.model = ?{}",
            keys.len() + 1
        );
        let mut bind: Vec<rusqlite::types::Value> =
            keys.into_iter().map(rusqlite::types::Value::Text).collect();
        bind.push(rusqlite::types::Value::Text(model.to_string()));

        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(bind), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
            })
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            let (id_s, blob) = row.map_err(|e| BrainError::Storage(e.to_string()))?;
            if blob.len() % 4 != 0 {
                continue;
            }
            let vec: Vec<f32> = blob
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect();
            out.push((MemoryId::parse(id_s)?, vec));
        }
        Ok(out)
    }

    /// Create a directed relation link between two memories within authorized scope.
    pub fn link_memories(
        &self,
        from_id: &MemoryId,
        to_id: &MemoryId,
        relation: &str,
        authorized_scope: &MemoryScope,
    ) -> Result<MemoryLink> {
        let relation_clean = relation.trim();
        if relation_clean.is_empty() || relation_clean.len() > 64 {
            return Err(BrainError::Validation(
                "relation must be 1..=64 characters".into(),
            ));
        }
        let _ = self.get_memory_scoped(from_id, authorized_scope)?;
        let _ = self.get_memory_scoped(to_id, authorized_scope)?;
        let now = Utc::now();
        self.conn
            .execute(
                "INSERT OR IGNORE INTO memory_links (from_id, to_id, relation, created_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    from_id.as_str(),
                    to_id.as_str(),
                    relation_clean,
                    now.to_rfc3339()
                ],
            )
            .map_err(|e| BrainError::Storage(format!("failed to link memories: {e}")))?;
        Ok(MemoryLink {
            from_id: from_id.clone(),
            to_id: to_id.clone(),
            relation: relation_clean.to_string(),
            created_at: now,
        })
    }

    /// List outgoing and incoming links for a memory.
    pub fn list_links(&self, memory_id: &MemoryId) -> Result<Vec<MemoryLink>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT from_id, to_id, relation, created_at
                 FROM memory_links
                 WHERE from_id = ?1 OR to_id = ?1
                 ORDER BY created_at DESC",
            )
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![memory_id.as_str()], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            let (f, t, rel, ts) = row.map_err(|e| BrainError::Storage(e.to_string()))?;
            out.push(MemoryLink {
                from_id: MemoryId::parse(f)?,
                to_id: MemoryId::parse(t)?,
                relation: rel,
                created_at: parse_ts(&ts)?,
            });
        }
        Ok(out)
    }

    /// Start and persist an agent session.
    pub fn start_session(&self, session: &Session) -> Result<()> {
        validate_scope(&session.scope)?;
        let agent_json = serde_json::to_string(&session.agent)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;
        let scope_json = serde_json::to_string(&session.scope)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;
        self.conn
            .execute(
                "INSERT INTO sessions (id, agent_json, scope_key, scope_json, started_at, ended_at, summary)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    session.id.as_str(),
                    agent_json,
                    session.scope.canonical_key(),
                    scope_json,
                    session.started_at.to_rfc3339(),
                    session.ended_at.map(|t| t.to_rfc3339()),
                    session.summary,
                ],
            )
            .map_err(|e| BrainError::Storage(format!("failed to insert session: {e}")))?;
        Ok(())
    }

    pub fn end_session(&self, session_id: &SessionId, summary: Option<&str>) -> Result<()> {
        let updated = self
            .conn
            .execute(
                "UPDATE sessions SET ended_at = ?1, summary = COALESCE(?2, summary) WHERE id = ?3",
                params![Utc::now().to_rfc3339(), summary, session_id.as_str()],
            )
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        if updated == 0 {
            return Err(BrainError::NotFound(format!(
                "session '{session_id}' not found"
            )));
        }
        Ok(())
    }

    /// Create and persist a task checkpoint (with pre-persistence secret redaction).
    pub fn create_checkpoint(&self, req: CreateCheckpointRequest) -> Result<Checkpoint> {
        validate_checkpoint_request(&req)?;

        let redact_if = |s: String| -> String {
            if self.redact_secrets {
                redact_text(&s).redacted
            } else {
                s
            }
        };
        let redact_vec = |v: Vec<String>| -> Vec<String> {
            if self.redact_secrets {
                v.into_iter().map(|s| redact_text(&s).redacted).collect()
            } else {
                v
            }
        };

        let checkpoint = Checkpoint {
            id: CheckpointId::new(),
            task_id: req.task_id,
            session_id: req.session_id,
            scope: req.scope,
            agent: req.agent,
            objective: redact_if(req.objective),
            status: req.status,
            completed: redact_vec(req.completed),
            remaining: redact_vec(req.remaining),
            blockers: redact_vec(req.blockers),
            relevant_files: req.relevant_files,
            decisions: redact_vec(req.decisions),
            failed_attempts: redact_vec(req.failed_attempts),
            open_questions: redact_vec(req.open_questions),
            next_action: req.next_action.map(redact_if),
            associated_memories: req.associated_memories,
            evidence: req.evidence,
            created_at: Utc::now(),
        };

        let scope_json = serde_json::to_string(&checkpoint.scope)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;
        let agent_json = serde_json::to_string(&checkpoint.agent)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;
        let body_json = serde_json::to_string(&checkpoint)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;

        self.conn
            .execute(
                "INSERT INTO checkpoints
                 (id, task_id, session_id, scope_key, scope_json, agent_json, objective, status, body_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    checkpoint.id.as_str(),
                    checkpoint.task_id.as_ref().map(brain_core::TaskId::as_str),
                    checkpoint.session_id.as_ref().map(SessionId::as_str),
                    checkpoint.scope.canonical_key(),
                    scope_json,
                    agent_json,
                    checkpoint.objective,
                    checkpoint.status,
                    body_json,
                    checkpoint.created_at.to_rfc3339(),
                ],
            )
            .map_err(|e| BrainError::Storage(format!("failed to insert checkpoint: {e}")))?;

        Ok(checkpoint)
    }

    pub fn list_checkpoints(
        &self,
        authorized_scope: &MemoryScope,
        limit: usize,
    ) -> Result<Vec<Checkpoint>> {
        let keys = authorized_scope.authorized_read_keys();
        let placeholders = placeholders_for(keys.len());
        let sql = format!(
            "SELECT body_json FROM checkpoints
             WHERE scope_key IN ({placeholders})
             ORDER BY created_at DESC
             LIMIT ?"
        );
        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let mut bind_values: Vec<rusqlite::types::Value> =
            keys.into_iter().map(rusqlite::types::Value::Text).collect();
        bind_values.push(rusqlite::types::Value::Integer(limit as i64));

        let rows = stmt
            .query_map(rusqlite::params_from_iter(bind_values), |row| {
                row.get::<_, String>(0)
            })
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        let mut out = Vec::new();
        for row in rows {
            let body = row.map_err(|e| BrainError::Storage(e.to_string()))?;
            out.push(
                serde_json::from_str(&body)
                    .map_err(|e| BrainError::Serialization(e.to_string()))?,
            );
        }
        Ok(out)
    }

    pub fn latest_checkpoint(&self, authorized_scope: &MemoryScope) -> Result<Option<Checkpoint>> {
        Ok(self
            .list_checkpoints(authorized_scope, 1)?
            .into_iter()
            .next())
    }

    /// Create a cross-agent handoff package.
    pub fn create_handoff(&self, req: CreateHandoffRequest) -> Result<Handoff> {
        validate_scope(&req.scope)?;
        if req.summary.trim().is_empty() || req.summary.len() > 8192 {
            return Err(BrainError::Validation(
                "handoff summary must be 1..=8192 bytes".into(),
            ));
        }

        let summary = if self.redact_secrets {
            redact_text(&req.summary).redacted
        } else {
            req.summary
        };
        let warnings: Vec<String> = if self.redact_secrets {
            req.warnings
                .into_iter()
                .map(|w| redact_text(&w).redacted)
                .collect()
        } else {
            req.warnings
        };

        let handoff = Handoff {
            id: HandoffId::new(),
            scope: req.scope,
            from_agent: req.from_agent,
            to_harness: req.to_harness,
            checkpoint_id: req.checkpoint_id,
            summary,
            memory_ids: req.memory_ids,
            warnings,
            created_at: Utc::now(),
        };

        let scope_json = serde_json::to_string(&handoff.scope)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;
        let from_json = serde_json::to_string(&handoff.from_agent)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;
        let mems_json = serde_json::to_string(&handoff.memory_ids)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;
        let warnings_json = serde_json::to_string(&handoff.warnings)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;

        self.conn
            .execute(
                "INSERT INTO handoffs
                 (id, scope_key, scope_json, from_agent_json, to_harness, checkpoint_id, summary, memory_ids_json, warnings_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    handoff.id.as_str(),
                    handoff.scope.canonical_key(),
                    scope_json,
                    from_json,
                    handoff.to_harness,
                    handoff.checkpoint_id.as_ref().map(CheckpointId::as_str),
                    handoff.summary,
                    mems_json,
                    warnings_json,
                    handoff.created_at.to_rfc3339(),
                ],
            )
            .map_err(|e| BrainError::Storage(format!("failed to insert handoff: {e}")))?;

        Ok(handoff)
    }

    pub fn list_handoffs(
        &self,
        authorized_scope: &MemoryScope,
        limit: usize,
    ) -> Result<Vec<Handoff>> {
        let keys = authorized_scope.authorized_read_keys();
        let placeholders = placeholders_for(keys.len());
        let sql = format!(
            "SELECT id, scope_json, from_agent_json, to_harness, checkpoint_id, summary, memory_ids_json, warnings_json, created_at
             FROM handoffs
             WHERE scope_key IN ({placeholders})
             ORDER BY created_at DESC
             LIMIT ?"
        );
        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let mut bind_values: Vec<rusqlite::types::Value> =
            keys.into_iter().map(rusqlite::types::Value::Text).collect();
        bind_values.push(rusqlite::types::Value::Integer(limit as i64));

        let rows = stmt
            .query_map(rusqlite::params_from_iter(bind_values), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                ))
            })
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        let mut out = Vec::new();
        for row in rows {
            let (id, scope_j, from_j, to_h, chk, summary, mems_j, warn_j, ts) =
                row.map_err(|e| BrainError::Storage(e.to_string()))?;
            out.push(Handoff {
                id: HandoffId::parse(id)?,
                scope: serde_json::from_str(&scope_j)
                    .map_err(|e| BrainError::Serialization(e.to_string()))?,
                from_agent: serde_json::from_str(&from_j)
                    .map_err(|e| BrainError::Serialization(e.to_string()))?,
                to_harness: to_h,
                checkpoint_id: chk.map(CheckpointId::parse).transpose()?,
                summary,
                memory_ids: serde_json::from_str(&mems_j)
                    .map_err(|e| BrainError::Serialization(e.to_string()))?,
                warnings: serde_json::from_str(&warn_j)
                    .map_err(|e| BrainError::Serialization(e.to_string()))?,
                created_at: parse_ts(&ts)?,
            });
        }
        Ok(out)
    }

    /// Ingest a normalized event with idempotency and deterministic extraction.
    pub fn ingest_event(&mut self, req: IngestEventRequest) -> Result<IngestOutcome> {
        validate_scope(&req.scope)?;
        let raw_payload = serde_json::to_string(&req.payload)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;
        if raw_payload.len() > brain_core::validation::MAX_EVENT_PAYLOAD_BYTES {
            return Err(BrainError::Validation(
                "event payload exceeds maximum allowed size".into(),
            ));
        }

        // Check idempotency key first.
        if let Some(key) = &req.idempotency_key {
            let existing: Option<(String, String, String, String, String, String)> = self
                .conn
                .query_row(
                    "SELECT id, kind, source_json, scope_json, timestamp, payload_json
                     FROM events WHERE idempotency_key = ?1",
                    params![key],
                    |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                            row.get(5)?,
                        ))
                    },
                )
                .optional()
                .map_err(|e| BrainError::Storage(e.to_string()))?;

            if let Some((id, kind_s, src_j, scope_j, ts_s, payload_j)) = existing {
                let envelope = EventEnvelope {
                    id: EventId::parse(id)?,
                    schema_version: CURRENT_SCHEMA_VERSION,
                    kind: kind_s.parse()?,
                    source: serde_json::from_str(&src_j)
                        .map_err(|e| BrainError::Serialization(e.to_string()))?,
                    session_id: req.session_id,
                    scope: serde_json::from_str(&scope_j)
                        .map_err(|e| BrainError::Serialization(e.to_string()))?,
                    idempotency_key: req.idempotency_key,
                    timestamp: parse_ts(&ts_s)?,
                    payload: serde_json::from_str(&payload_j)
                        .map_err(|e| BrainError::Serialization(e.to_string()))?,
                };
                return Ok(IngestOutcome {
                    event: envelope,
                    duplicate: true,
                    extracted_memories: Vec::new(),
                });
            }
        }

        let clean_payload = if self.redact_secrets {
            redact_json_value(&req.payload)
        } else {
            req.payload
        };

        let envelope = EventEnvelope {
            id: EventId::new(),
            schema_version: CURRENT_SCHEMA_VERSION,
            kind: req.kind,
            source: req.source,
            session_id: req.session_id,
            scope: req.scope,
            idempotency_key: req.idempotency_key,
            timestamp: req.timestamp.unwrap_or_else(Utc::now),
            payload: clean_payload,
        };

        let source_json = serde_json::to_string(&envelope.source)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;
        let scope_json = serde_json::to_string(&envelope.scope)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;
        let payload_json = serde_json::to_string(&envelope.payload)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| BrainError::Storage(format!("failed to start event tx: {e}")))?;

        tx.execute(
            "INSERT INTO events
             (id, schema_version, kind, source_json, session_id, scope_key, scope_json, idempotency_key, timestamp, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                envelope.id.as_str(),
                envelope.schema_version,
                envelope.kind.as_str(),
                source_json,
                envelope.session_id.as_ref().map(SessionId::as_str),
                envelope.scope.canonical_key(),
                scope_json,
                envelope.idempotency_key,
                envelope.timestamp.to_rfc3339(),
                payload_json,
            ],
        )
        .map_err(|e| BrainError::Storage(format!("failed to store event: {e}")))?;

        let event_seq = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO events_fts (event_id, seq, scope_key, session_id, kind, payload_text)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                envelope.id.as_str(),
                event_seq,
                envelope.scope.canonical_key(),
                envelope.session_id.as_ref().map_or("", SessionId::as_str),
                envelope.kind.as_str(),
                payload_json,
            ],
        )
        .map_err(|e| BrainError::Storage(format!("failed to index event in FTS5: {e}")))?;

        tx.commit()
            .map_err(|e| BrainError::Storage(format!("failed to commit event: {e}")))?;

        // Deterministic extraction for high-signal structured events.
        let mut extracted_memories = Vec::new();
        if let Some(mem_req) = extract_memory_from_event(&envelope) {
            let outcome = self.remember(mem_req)?;
            if !outcome.deduplicated {
                extracted_memories.push(outcome.memory.id);
            }
        }

        Ok(IngestOutcome {
            event: envelope,
            duplicate: false,
            extracted_memories,
        })
    }

    /// Collect status summary for `authorized_scope` (or global DB stats if `None`).
    pub fn status_summary(&self, authorized_scope: Option<&MemoryScope>) -> Result<StatusSummary> {
        let schema_version = current_version(&self.conn)?;

        let (
            total_memories,
            current_memories,
            historical_memories,
            by_kind,
            checkpoints,
            handoffs,
            open_conflicts,
            events,
        ) = if let Some(scope) = authorized_scope {
            let keys = scope.authorized_read_keys();
            let ph = placeholders_for(keys.len());
            let bind = || -> Vec<rusqlite::types::Value> {
                keys.iter()
                    .cloned()
                    .map(rusqlite::types::Value::Text)
                    .collect()
            };
            let count = |sql: &str| -> Result<u64> {
                self.conn
                    .query_row(sql, rusqlite::params_from_iter(bind()), |r| {
                        r.get::<_, i64>(0)
                    })
                    .map(|v| v.max(0) as u64)
                    .map_err(|e| BrainError::Storage(e.to_string()))
            };

            let total = count(&format!(
                "SELECT COUNT(*) FROM memories WHERE scope_key IN ({ph})"
            ))?;
            let current = count(&format!(
                "SELECT COUNT(*) FROM memories WHERE scope_key IN ({ph}) AND {CURRENT_MEMORY_SQL}"
            ))?;
            let chk = count(&format!(
                "SELECT COUNT(*) FROM checkpoints WHERE scope_key IN ({ph})"
            ))?;
            let hnd = count(&format!(
                "SELECT COUNT(*) FROM handoffs WHERE scope_key IN ({ph})"
            ))?;
            let cnf = count(&format!(
                "SELECT COUNT(*) FROM memory_conflicts WHERE scope_key IN ({ph}) AND status = 'open'"
            ))?;
            let evt = count(&format!(
                "SELECT COUNT(*) FROM events WHERE scope_key IN ({ph})"
            ))?;

            let mut by_kind = BTreeMap::new();
            let mut stmt = self
                    .conn
                    .prepare(&format!(
                        "SELECT kind, COUNT(*) FROM memories WHERE scope_key IN ({ph}) AND {CURRENT_MEMORY_SQL} GROUP BY kind"
                    ))
                    .map_err(|e| BrainError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map(rusqlite::params_from_iter(bind()), |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
                })
                .map_err(|e| BrainError::Storage(e.to_string()))?;
            for r in rows {
                let (k, c) = r.map_err(|e| BrainError::Storage(e.to_string()))?;
                by_kind.insert(k, c.max(0) as u64);
            }

            (
                total,
                current,
                total.saturating_sub(current),
                by_kind,
                chk,
                hnd,
                cnf,
                evt,
            )
        } else {
            let count = |sql: &str| -> Result<u64> {
                self.conn
                    .query_row(sql, [], |r| r.get::<_, i64>(0))
                    .map(|v| v.max(0) as u64)
                    .map_err(|e| BrainError::Storage(e.to_string()))
            };
            let total = count("SELECT COUNT(*) FROM memories")?;
            let current = count(&format!(
                "SELECT COUNT(*) FROM memories WHERE {CURRENT_MEMORY_SQL}"
            ))?;
            let chk = count("SELECT COUNT(*) FROM checkpoints")?;
            let hnd = count("SELECT COUNT(*) FROM handoffs")?;
            let cnf = count("SELECT COUNT(*) FROM memory_conflicts WHERE status = 'open'")?;
            let evt = count("SELECT COUNT(*) FROM events")?;

            let mut by_kind = BTreeMap::new();
            let mut stmt = self
                .conn
                .prepare(&format!(
                    "SELECT kind, COUNT(*) FROM memories WHERE {CURRENT_MEMORY_SQL} GROUP BY kind"
                ))
                .map_err(|e| BrainError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
                .map_err(|e| BrainError::Storage(e.to_string()))?;
            for r in rows {
                let (k, c) = r.map_err(|e| BrainError::Storage(e.to_string()))?;
                by_kind.insert(k, c.max(0) as u64);
            }

            (
                total,
                current,
                total.saturating_sub(current),
                by_kind,
                chk,
                hnd,
                cnf,
                evt,
            )
        };

        let database_bytes = self
            .db_path
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok().map(|m| m.len()));

        Ok(StatusSummary {
            database_path: self.db_path.clone(),
            schema_version,
            total_memories,
            current_memories,
            historical_memories,
            by_kind,
            checkpoints,
            handoffs,
            open_conflicts,
            events,
            database_bytes,
        })
    }

    /// Run SQLite integrity, WAL, and FTS5 consistency checks.
    pub fn doctor(&self) -> Result<DoctorReport> {
        let integrity_check: String = self
            .conn
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let journal_mode: String = self
            .conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let fk: i64 = self
            .conn
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let schema_version = current_version(&self.conn)?;
        let current_memories_count: u64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM memories WHERE status IN ('proposed','active','verified','disputed')",
                [],
                |r| r.get::<_, i64>(0),
            )
            .map(|v| v.max(0) as u64)
            .map_err(|e| BrainError::Storage(e.to_string()))?;
        let fts_entries_count: u64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM memories_fts", [], |r| {
                r.get::<_, i64>(0)
            })
            .map(|v| v.max(0) as u64)
            .map_err(|e| BrainError::Storage(e.to_string()))?;

        let fts_in_sync = current_memories_count == fts_entries_count;
        let mut notes = Vec::new();
        if !fts_in_sync {
            notes.push(format!(
                "FTS5 index count ({fts_entries_count}) differs from current memories ({current_memories_count})"
            ));
        }
        if self.db_path.is_some() && !journal_mode.eq_ignore_ascii_case("wal") {
            notes.push(format!(
                "expected journal_mode=wal for persistent DB, got '{journal_mode}'"
            ));
        }

        let ok = integrity_check == "ok" && fk == 1 && fts_in_sync;
        Ok(DoctorReport {
            ok,
            integrity_check,
            journal_mode,
            foreign_keys: fk == 1,
            schema_version,
            current_memories_count,
            fts_entries_count,
            fts_in_sync,
            notes,
        })
    }
}

const MEMORY_COLUMNS: &str = "id, schema_version, kind, scope_json, title, content, content_hash, status, provenance_json, evidence_json, tags_json, importance, confidence_json, redaction_count, suspicious_flags_json, created_at, updated_at, valid_from, valid_until, revision, supersedes, superseded_by";

/// Create `dir` readable only by the current user. An existing directory is left as it is.
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// Make the database readable only by the current user, including files from older versions.
///
/// Creating the file up front leaves no moment at which SQLite's more open default applies, and
/// SQLite gives new WAL and shared-memory files the same permissions as the database.
#[cfg(unix)]
fn restrict_database_files(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    // `create_new` matters: opening and closing an existing database would drop the POSIX locks
    // held by any other SQLite connection in this process.
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
    {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    for suffix in ["", "-wal", "-shm"] {
        let mut name = path.as_os_str().to_os_string();
        name.push(suffix);
        if let Ok(meta) = std::fs::metadata(&name)
            && meta.permissions().mode() & 0o077 != 0
        {
            // Fails only for files owned by someone else, whose permissions are theirs to set.
            let _ = std::fs::set_permissions(&name, std::fs::Permissions::from_mode(0o600));
        }
    }
    Ok(())
}

#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)]
fn restrict_database_files(_path: &Path) -> std::io::Result<()> {
    // Windows user-profile directories are already private to the user.
    Ok(())
}

fn configure_connection(
    conn: &mut Connection,
    busy_timeout_ms: u32,
    enable_wal: bool,
) -> Result<()> {
    conn.busy_timeout(Duration::from_millis(u64::from(busy_timeout_ms)))
        .map_err(|e| BrainError::Storage(format!("failed to set busy_timeout: {e}")))?;
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = NORMAL;")
        .map_err(|e| BrainError::Storage(format!("failed to configure pragmas: {e}")))?;
    if enable_wal {
        let mut last_err = None;
        for attempt in 0..25 {
            match conn.query_row::<String, _, _>("PRAGMA journal_mode = WAL", [], |r| r.get(0)) {
                Ok(_) => {
                    last_err = None;
                    break;
                }
                Err(e) => {
                    let is_busy = matches!(
                        e.sqlite_error_code(),
                        Some(
                            rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
                        )
                    );
                    if is_busy && attempt < 24 {
                        std::thread::sleep(Duration::from_millis(20));
                        last_err = Some(e);
                        continue;
                    }
                    return Err(BrainError::Storage(format!(
                        "failed to enable WAL mode: {e}"
                    )));
                }
            }
        }
        if let Some(e) = last_err {
            return Err(BrainError::Storage(format!(
                "failed to enable WAL mode: {e}"
            )));
        }
    }
    Ok(())
}

fn insert_memory_tx(tx: &Transaction<'_>, mem: &Memory) -> Result<()> {
    let scope_json =
        serde_json::to_string(&mem.scope).map_err(|e| BrainError::Serialization(e.to_string()))?;
    let prov_json = serde_json::to_string(&mem.provenance)
        .map_err(|e| BrainError::Serialization(e.to_string()))?;
    let ev_json = serde_json::to_string(&mem.evidence)
        .map_err(|e| BrainError::Serialization(e.to_string()))?;
    let tags_json =
        serde_json::to_string(&mem.tags).map_err(|e| BrainError::Serialization(e.to_string()))?;
    let conf_json = mem
        .confidence
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| BrainError::Serialization(e.to_string()))?;
    let flags_json = serde_json::to_string(&mem.suspicious_flags)
        .map_err(|e| BrainError::Serialization(e.to_string()))?;

    tx.execute(
        "INSERT INTO memories (
            id, schema_version, kind, scope_kind, scope_key, scope_json,
            title, content, content_hash, status, provenance_json, evidence_json,
            tags_json, importance, confidence_json, redaction_count, suspicious_flags_json,
            created_at, updated_at, valid_from, valid_until, revision, supersedes, superseded_by
         ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6,
            ?7, ?8, ?9, ?10, ?11, ?12,
            ?13, ?14, ?15, ?16, ?17,
            ?18, ?19, ?20, ?21, ?22, ?23, ?24
         )",
        params![
            mem.id.as_str(),
            mem.schema_version,
            mem.kind.as_str(),
            mem.scope.kind().as_str(),
            mem.scope.canonical_key(),
            scope_json,
            mem.title,
            mem.content,
            mem.content_hash,
            mem.status.as_str(),
            prov_json,
            ev_json,
            tags_json,
            mem.importance.as_str(),
            conf_json,
            mem.redaction_count,
            flags_json,
            mem.created_at.to_rfc3339(),
            mem.updated_at.to_rfc3339(),
            mem.valid_from.map(|t| t.to_rfc3339()),
            mem.valid_until.map(|t| t.to_rfc3339()),
            mem.revision as i64,
            mem.supersedes.as_ref().map(MemoryId::as_str),
            mem.superseded_by.as_ref().map(MemoryId::as_str),
        ],
    )
    .map_err(|e| BrainError::Storage(format!("failed to insert memory: {e}")))?;

    if mem.status.is_current() {
        insert_fts_tx(tx, mem)?;
    }

    tx.execute(
        "INSERT INTO memory_revisions (memory_id, revision, title, content, status, reason, recorded_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            mem.id.as_str(),
            mem.revision as i64,
            mem.title,
            mem.content,
            mem.status.as_str(),
            "created",
            mem.created_at.to_rfc3339(),
        ],
    )
    .map_err(|e| BrainError::Storage(format!("failed to insert initial revision: {e}")))?;

    Ok(())
}

fn insert_fts_tx(tx: &Transaction<'_>, mem: &Memory) -> Result<()> {
    let tags_text = mem.tags.join(" ");
    tx.execute(
        "INSERT INTO memories_fts (memory_id, scope_key, title, content, tags)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            mem.id.as_str(),
            mem.scope.canonical_key(),
            mem.title.as_deref().unwrap_or(""),
            mem.content,
            tags_text,
        ],
    )
    .map_err(|e| BrainError::Storage(format!("failed to insert FTS entry: {e}")))?;
    Ok(())
}

fn fetch_memory_conn(conn: &Connection, id: &str) -> Result<Memory> {
    let sql = format!("SELECT {MEMORY_COLUMNS} FROM memories WHERE id = ?1");
    conn.query_row(&sql, params![id], row_to_memory)
        .optional()
        .map_err(|e| BrainError::Storage(e.to_string()))?
        .ok_or_else(|| BrainError::NotFound(format!("memory '{id}' not found")))?
}

fn fetch_memory_tx(tx: &Transaction<'_>, id: &str) -> Result<Memory> {
    let sql = format!("SELECT {MEMORY_COLUMNS} FROM memories WHERE id = ?1");
    tx.query_row(&sql, params![id], row_to_memory)
        .optional()
        .map_err(|e| BrainError::Storage(e.to_string()))?
        .ok_or_else(|| BrainError::NotFound(format!("memory '{id}' not found")))?
}

pub fn row_to_memory(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<Memory>> {
    let id: String = row.get(0)?;
    let schema_version: u32 = row.get(1)?;
    let kind_s: String = row.get(2)?;
    let scope_j: String = row.get(3)?;
    let title: Option<String> = row.get(4)?;
    let content: String = row.get(5)?;
    let content_hash: String = row.get(6)?;
    let status_s: String = row.get(7)?;
    let prov_j: String = row.get(8)?;
    let ev_j: String = row.get(9)?;
    let tags_j: String = row.get(10)?;
    let imp_s: String = row.get(11)?;
    let conf_j: Option<String> = row.get(12)?;
    let redaction_count: u32 = row.get(13)?;
    let flags_j: String = row.get(14)?;
    let created_s: String = row.get(15)?;
    let updated_s: String = row.get(16)?;
    let valid_from_raw: Option<String> = row.get(17)?;
    let valid_until_raw: Option<String> = row.get(18)?;
    let revision: i64 = row.get(19)?;
    let supersedes_s: Option<String> = row.get(20)?;
    let superseded_by_s: Option<String> = row.get(21)?;

    let parsed = (|| -> Result<Memory> {
        Ok(Memory {
            id: MemoryId::parse(id)?,
            schema_version,
            kind: kind_s.parse()?,
            scope: serde_json::from_str(&scope_j)
                .map_err(|e| BrainError::Serialization(e.to_string()))?,
            title,
            content,
            content_hash,
            status: status_s.parse()?,
            provenance: serde_json::from_str(&prov_j)
                .map_err(|e| BrainError::Serialization(e.to_string()))?,
            evidence: serde_json::from_str(&ev_j)
                .map_err(|e| BrainError::Serialization(e.to_string()))?,
            tags: serde_json::from_str(&tags_j)
                .map_err(|e| BrainError::Serialization(e.to_string()))?,
            importance: imp_s.parse()?,
            confidence: conf_j
                .as_deref()
                .map(serde_json::from_str)
                .transpose()
                .map_err(|e| BrainError::Serialization(e.to_string()))?,
            redaction_count,
            suspicious_flags: serde_json::from_str(&flags_j)
                .map_err(|e| BrainError::Serialization(e.to_string()))?,
            created_at: parse_ts(&created_s)?,
            updated_at: parse_ts(&updated_s)?,
            valid_from: valid_from_raw.as_deref().map(parse_ts).transpose()?,
            valid_until: valid_until_raw.as_deref().map(parse_ts).transpose()?,
            revision: revision.max(0) as u64,
            supersedes: supersedes_s.map(MemoryId::parse).transpose()?,
            superseded_by: superseded_by_s.map(MemoryId::parse).transpose()?,
        })
    })();

    Ok(parsed)
}

fn parse_ts(s: &str) -> Result<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|e| BrainError::Serialization(format!("invalid timestamp '{s}': {e}")))
}

fn placeholders_for(n: usize) -> String {
    std::iter::repeat_n("?", n).collect::<Vec<_>>().join(", ")
}

fn redact_json_value(v: &Value) -> Value {
    match v {
        Value::String(s) => Value::String(redact_text(s).redacted),
        Value::Array(arr) => Value::Array(arr.iter().map(redact_json_value).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, val)| (k.clone(), redact_json_value(val)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn extract_memory_from_event(event: &EventEnvelope) -> Option<CreateMemoryRequest> {
    let make_prov = || Provenance {
        source_kind: SourceKind::HookIngested,
        agent: Some(event.source.clone()),
        session_id: event.session_id.clone(),
        event_id: Some(event.id.clone()),
        repository_id: event.scope.repository_id().cloned(),
        commit: None,
        recorded_at: event.timestamp,
    };

    match &event.kind {
        EventKind::DecisionRecorded => {
            let content = event.payload.get("content")?.as_str()?.trim();
            if content.is_empty() {
                return None;
            }
            let title = event
                .payload
                .get("title")
                .and_then(Value::as_str)
                .map(ToString::to_string);
            Some(CreateMemoryRequest {
                kind: MemoryKind::Decision,
                scope: event.scope.clone(),
                title,
                content: content.to_string(),
                status: Some(MemoryStatus::Active),
                provenance: make_prov(),
                evidence: Vec::new(),
                tags: vec!["event-extracted".into()],
                importance: Importance::High,
                confidence: None,
                valid_from: None,
                valid_until: None,
                supersedes: None,
            })
        }
        EventKind::TestExecuted => {
            let passed = event.payload.get("passed").and_then(Value::as_bool)?;
            if passed {
                return None;
            }
            // Without a test name or summary there is nothing useful to remember.
            if event.payload.get("test").is_none() && event.payload.get("summary").is_none() {
                return None;
            }
            let summary = event
                .payload
                .get("summary")
                .and_then(Value::as_str)
                .unwrap_or("test execution failed");
            let test_name = event
                .payload
                .get("test")
                .and_then(Value::as_str)
                .unwrap_or("unnamed_test");
            Some(CreateMemoryRequest {
                kind: MemoryKind::Negative,
                scope: event.scope.clone(),
                title: Some(format!("Failed test: {test_name}")),
                content: format!("Test '{test_name}' failed: {summary}"),
                status: Some(MemoryStatus::Active),
                provenance: make_prov(),
                evidence: Vec::new(),
                tags: vec!["test-failure".into(), "event-extracted".into()],
                importance: Importance::Normal,
                confidence: None,
                valid_from: None,
                valid_until: None,
                supersedes: None,
            })
        }
        _ => None,
    }
}

fn keyword_set(text: &str) -> std::collections::HashSet<String> {
    const STOP: &[&str] = &[
        "the", "and", "for", "with", "that", "this", "from", "into", "over", "use", "using", "not",
        "never", "avoid", "instead", "should", "must", "default",
    ];
    text.split(|c: char| !c.is_alphanumeric())
        .map(str::to_ascii_lowercase)
        .filter(|t| t.len() >= 3 && !STOP.contains(&t.as_str()))
        .collect()
}

fn has_negation(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "do not ",
        "don't ",
        "never ",
        "avoid ",
        "instead of ",
        "replaced ",
        "not use ",
        "deprecated",
    ]
    .iter()
    .any(|p| lower.contains(p))
}
