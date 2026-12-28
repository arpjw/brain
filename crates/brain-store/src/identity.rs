//! Keeps memories attached to a project when its repository identity or branch changes.

use brain_core::{
    BrainError, MemoryId, MemoryKind, MemoryScope, ProjectIdentity, RepositoryId, Result,
    content_fingerprint,
};
use chrono::Utc;
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::BrainStore;
use crate::store::CURRENT_MEMORY_SQL;

/// Outcome of matching a detected project against previously recorded identities.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectReconciliation {
    /// Earlier identities of this checkout whose records were moved to the current one.
    pub migrated_from: Vec<RepositoryId>,
    /// Identities recorded from this checkout that are not provably the same project
    /// (for example, `origin` now points elsewhere). Move them with `adopt_repository`.
    pub other_identities: Vec<RepositoryId>,
}

/// Every table that stores a serialized scope next to its canonical key.
const SCOPED_TABLES: [&str; 9] = [
    "memories",
    "memory_conflicts",
    "sessions",
    "checkpoints",
    "handoffs",
    "events",
    "hot_cache",
    "session_episodes",
    "event_notes",
];

#[allow(clippy::needless_pass_by_value)] // used as a `map_err` callback
fn storage(e: rusqlite::Error) -> BrainError {
    BrainError::Storage(format!("project identity update failed: {e}"))
}

#[allow(clippy::needless_pass_by_value)] // used as a `map_err` callback
fn encoding(e: serde_json::Error) -> BrainError {
    BrainError::Serialization(e.to_string())
}

impl BrainStore {
    /// Record the detected project, first moving records saved under this checkout's earlier
    /// identities (before `git init`, its first commit, or its `origin` remote).
    ///
    /// Only writes when something changed, so read commands can call it cheaply.
    pub fn reconcile_project(
        &mut self,
        identity: &ProjectIdentity,
    ) -> Result<ProjectReconciliation> {
        let known = self.recorded_checkouts(identity)?;
        let earlier = identity.earlier_ids();
        let (migrate, other): (Vec<_>, Vec<_>) =
            known.into_iter().partition(|id| earlier.contains(id));
        for old in &migrate {
            self.move_repository(old, identity)?;
        }

        let recorded: Option<String> = self
            .connection()
            .query_row(
                "SELECT identity_json FROM projects WHERE repository_id = ?1",
                params![identity.repository_id.as_str()],
                |r| r.get(0),
            )
            .optional()
            .map_err(storage)?;
        let current = serde_json::to_string(identity).map_err(encoding)?;
        if recorded.as_deref() != Some(current.as_str()) {
            self.upsert_project(identity)?;
        }
        Ok(ProjectReconciliation {
            migrated_from: migrate,
            other_identities: other,
        })
    }

    /// Explicitly move every record from repository `from` to the current project.
    pub fn adopt_repository(
        &mut self,
        from: &RepositoryId,
        identity: &ProjectIdentity,
    ) -> Result<usize> {
        if *from == identity.repository_id {
            return Err(BrainError::Validation(
                "this project already uses that repository ID".into(),
            ));
        }
        let moved = self.move_repository(from, identity)?;
        if moved == 0 {
            return Err(BrainError::NotFound(format!("no records for '{from}'")));
        }
        self.upsert_project(identity)?;
        Ok(moved)
    }

    /// Move durable current memories from a branch scope to the repository scope.
    ///
    /// Working and episodic memories, auto-captured command results, and exact duplicates of a
    /// repository memory stay where they are. Returns the affected IDs.
    pub fn promote_branch_memories(
        &mut self,
        repository_id: &RepositoryId,
        branch: &str,
        dry_run: bool,
    ) -> Result<Vec<MemoryId>> {
        let from = MemoryScope::Branch {
            workspace_id: None,
            repository_id: repository_id.clone(),
            branch: branch.to_string(),
        };
        let to = MemoryScope::Repository {
            workspace_id: None,
            repository_id: repository_id.clone(),
        };
        let to_key = to.canonical_key();
        let to_json = serde_json::to_string(&to).map_err(encoding)?;
        let candidates: Vec<_> = self
            .list_memories(&from, false, 100_000, 0)?
            .into_iter()
            .filter(|m| {
                m.scope.canonical_key() == from.canonical_key()
                    && !matches!(m.kind, MemoryKind::Working | MemoryKind::Episodic)
                    && !m.tags.iter().any(|t| t == "auto-captured")
            })
            .collect();

        let tx = self.begin()?;
        let mut promoted = Vec::new();
        for mem in candidates {
            let hash = content_fingerprint(mem.kind, &to, &mem.content);
            let duplicate: bool = tx
                .query_row(
                    &format!(
                        "SELECT EXISTS (SELECT 1 FROM memories
                         WHERE scope_key = ?1 AND content_hash = ?2 AND {CURRENT_MEMORY_SQL})"
                    ),
                    params![to_key, hash],
                    |r| r.get(0),
                )
                .map_err(storage)?;
            if duplicate {
                continue;
            }
            let revision = mem.revision + 1;
            let changed = tx
                .execute(
                    "UPDATE memories SET scope_key = ?1, scope_json = ?2, content_hash = ?3,
                            revision = ?4
                     WHERE id = ?5 AND revision = ?6",
                    params![
                        to_key,
                        to_json,
                        hash,
                        revision as i64,
                        mem.id.as_str(),
                        mem.revision as i64
                    ],
                )
                .map_err(storage)?;
            if changed == 0 {
                continue;
            }
            tx.execute(
                "UPDATE memories_fts SET scope_key = ?1 WHERE memory_id = ?2",
                params![to_key, mem.id.as_str()],
            )
            .map_err(storage)?;
            tx.execute(
                "INSERT INTO memory_revisions
                 (memory_id, revision, title, content, status, reason, recorded_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    mem.id.as_str(),
                    revision as i64,
                    mem.title,
                    mem.content,
                    mem.status.as_str(),
                    format!("promoted from branch '{branch}' to repository"),
                    Utc::now().to_rfc3339()
                ],
            )
            .map_err(storage)?;
            promoted.push(mem.id);
        }
        if !dry_run {
            tx.commit().map_err(storage)?;
        }
        Ok(promoted)
    }

    fn begin(&mut self) -> Result<Transaction<'_>> {
        self.connection_mut()
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)
    }

    /// Other identities last recorded from the same directory on disk.
    fn recorded_checkouts(&self, identity: &ProjectIdentity) -> Result<Vec<RepositoryId>> {
        let mut stmt = self
            .connection()
            .prepare("SELECT identity_json FROM projects WHERE repository_id <> ?1")
            .map_err(storage)?;
        let rows = stmt
            .query_map(params![identity.repository_id.as_str()], |r| {
                r.get::<_, String>(0)
            })
            .map_err(storage)?;
        let mut out = Vec::new();
        for row in rows {
            let raw = row.map_err(storage)?;
            if let Ok(previous) = serde_json::from_str::<ProjectIdentity>(&raw)
                && identity.same_checkout(&previous)
            {
                out.push(previous.repository_id);
            }
        }
        Ok(out)
    }

    fn move_repository(&mut self, from: &RepositoryId, to: &ProjectIdentity) -> Result<usize> {
        let target = &to.repository_id;
        let tx = self.begin()?;
        let mut moved = 0;
        for table in SCOPED_TABLES {
            for (old_key, old_json) in scopes_of(&tx, table, from)? {
                let mut value: Value = serde_json::from_str(&old_json).map_err(encoding)?;
                value["repository_id"] = Value::from(target.as_str());
                let scope: MemoryScope = serde_json::from_value(value).map_err(encoding)?;
                let new_key = scope.canonical_key();
                let new_json = serde_json::to_string(&scope).map_err(encoding)?;

                if table == "memories" {
                    rehash_memories(&tx, &old_key, &old_json, &scope)?;
                }
                if table == "checkpoints" {
                    tx.execute(
                        "UPDATE checkpoints SET body_json = json_set(body_json, '$.scope', json(?1))
                         WHERE scope_key = ?2 AND scope_json = ?3",
                        params![new_json, old_key, old_json],
                    )
                    .map_err(storage)?;
                }
                // Keyed tables may already hold the same key under the new identity; keep that one.
                moved += tx
                    .execute(
                        &format!(
                            "UPDATE {table} SET scope_key = ?1, scope_json = ?2
                             WHERE scope_key = ?3 AND scope_json = ?4
                               AND NOT ({})",
                            conflict_clause(table)
                        ),
                        params![new_key, new_json, old_key, old_json],
                    )
                    .map_err(storage)?;
                if table == "hot_cache" || table == "session_episodes" {
                    tx.execute(
                        &format!("DELETE FROM {table} WHERE scope_key = ?1 AND scope_json = ?2"),
                        params![old_key, old_json],
                    )
                    .map_err(storage)?;
                }
                if table == "memories" || table == "events" {
                    tx.execute(
                        &format!("UPDATE {table}_fts SET scope_key = ?1 WHERE scope_key = ?2"),
                        params![new_key, old_key],
                    )
                    .map_err(storage)?;
                }
            }
        }
        tx.execute(
            "UPDATE memories
             SET provenance_json = json_set(provenance_json, '$.repository_id', ?1)
             WHERE json_extract(provenance_json, '$.repository_id') = ?2",
            params![target.as_str(), from.as_str()],
        )
        .map_err(storage)?;
        tx.execute(
            "DELETE FROM projects WHERE repository_id = ?1",
            params![from.as_str()],
        )
        .map_err(storage)?;
        tx.commit().map_err(storage)?;
        Ok(moved)
    }
}

/// SQL that is true when the destination row already exists, for tables keyed by scope.
fn conflict_clause(table: &str) -> &'static str {
    match table {
        "hot_cache" => {
            "?1 <> ?3 AND EXISTS (SELECT 1 FROM hot_cache o WHERE o.scope_key = ?1 AND o.cache_key = hot_cache.cache_key)"
        }
        "session_episodes" => {
            "?1 <> ?3 AND EXISTS (SELECT 1 FROM session_episodes o WHERE o.scope_key = ?1 AND o.session_id = session_episodes.session_id)"
        }
        _ => "0",
    }
}

fn scopes_of(
    tx: &Transaction<'_>,
    table: &str,
    repo: &RepositoryId,
) -> Result<Vec<(String, String)>> {
    let mut stmt = tx
        .prepare(&format!(
            "SELECT DISTINCT scope_key, scope_json FROM {table}
             WHERE json_extract(scope_json, '$.repository_id') = ?1"
        ))
        .map_err(storage)?;
    let rows = stmt
        .query_map(params![repo.as_str()], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(storage)?;
    rows.collect::<rusqlite::Result<_>>().map_err(storage)
}

/// Content hashes include the scope, so deduplication needs them recomputed after a move.
fn rehash_memories(
    tx: &Transaction<'_>,
    old_key: &str,
    old_json: &str,
    scope: &MemoryScope,
) -> Result<()> {
    let rows: Vec<(String, String, String)> = {
        let mut stmt = tx
            .prepare(
                "SELECT id, kind, content FROM memories WHERE scope_key = ?1 AND scope_json = ?2",
            )
            .map_err(storage)?;
        let mapped = stmt
            .query_map(params![old_key, old_json], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .map_err(storage)?;
        mapped.collect::<rusqlite::Result<_>>().map_err(storage)?
    };
    for (id, kind, content) in rows {
        let kind: MemoryKind = kind.parse()?;
        tx.execute(
            "UPDATE memories SET content_hash = ?1 WHERE id = ?2",
            params![content_fingerprint(kind, scope, &content), id],
        )
        .map_err(storage)?;
    }
    Ok(())
}
