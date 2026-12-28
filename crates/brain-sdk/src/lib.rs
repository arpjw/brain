//! Ergonomic Rust SDK facade for embedding `brain` in custom agents and harnesses.
//!
//! ```no_run
//! use brain_core::{MemoryKind, MemoryScope};
//! use brain_sdk::BrainClient;
//!
//! let mut client = BrainClient::open_in_memory(MemoryScope::Global, "my-agent").unwrap();
//! client.remember_text(MemoryKind::Decision, Some("Storage"), "Use SQLite WAL mode.").unwrap();
//! let hits = client.recall("SQLite WAL", 5).unwrap();
//! assert_eq!(hits.hits.len(), 1);
//! ```

use std::path::Path;

use brain_core::{
    AgentIdentity, Checkpoint, ConflictId, ConflictStatus, CreateCheckpointRequest,
    CreateHandoffRequest, CreateMemoryRequest, Handoff, Importance, MemoryId, MemoryKind,
    MemoryScope, ProjectIdentity, Provenance, Result, SourceKind,
};
use brain_embeddings::{LocalHashEmbedder, index_memory, reindex_all};
use brain_retrieval::{
    ConsolidationReport, ContextPackage, ContextRequest, HybridSearchOptions, SearchQuery,
    SearchResponse, analyze_consolidation, assemble_context, search_memories,
    search_memories_hybrid,
};
use brain_store::{
    BrainStore, DoctorReport, MemoryLink, RememberOutcome, StatusSummary, SweepReport,
};
use chrono::Utc;

/// High-level Rust client for embedded local-first `brain` memory.
pub struct BrainClient {
    store: BrainStore,
    scope: MemoryScope,
    harness: String,
    embedder: LocalHashEmbedder,
    hybrid_enabled: bool,
}

impl BrainClient {
    /// Open a persistent database with an explicit scope and agent harness name.
    pub fn open(db_path: &Path, scope: MemoryScope, harness: impl Into<String>) -> Result<Self> {
        let store = BrainStore::open(db_path)?;
        Ok(Self {
            store,
            scope,
            harness: harness.into(),
            embedder: LocalHashEmbedder::default(),
            hybrid_enabled: true,
        })
    }

    /// Open a persistent database and auto-detect Git repository scope from `cwd`.
    pub fn open_for_directory(
        db_path: &Path,
        cwd: &Path,
        harness: impl Into<String>,
    ) -> Result<Self> {
        let identity = ProjectIdentity::detect(cwd);
        let scope = MemoryScope::Repository {
            workspace_id: None,
            repository_id: identity.repository_id.clone(),
        };
        let mut store = BrainStore::open(db_path)?;
        store.reconcile_project(&identity)?;
        Ok(Self {
            store,
            scope,
            harness: harness.into(),
            embedder: LocalHashEmbedder::default(),
            hybrid_enabled: true,
        })
    }

    /// Open an isolated in-memory database (great for tests and ephemeral sandboxes).
    pub fn open_in_memory(scope: MemoryScope, harness: impl Into<String>) -> Result<Self> {
        let store = BrainStore::open_in_memory()?;
        Ok(Self {
            store,
            scope,
            harness: harness.into(),
            embedder: LocalHashEmbedder::default(),
            hybrid_enabled: true,
        })
    }

    /// Toggle hybrid local-embedding indexing and retrieval (enabled by default).
    #[must_use]
    pub fn with_hybrid_embeddings(mut self, enabled: bool) -> Self {
        self.hybrid_enabled = enabled;
        self
    }

    pub fn scope(&self) -> &MemoryScope {
        &self.scope
    }

    pub fn store(&self) -> &BrainStore {
        &self.store
    }

    pub fn store_mut(&mut self) -> &mut BrainStore {
        &mut self.store
    }

    /// Persist a full [`CreateMemoryRequest`] and index its local embedding if hybrid mode is on.
    pub fn remember(&mut self, req: CreateMemoryRequest) -> Result<RememberOutcome> {
        let outcome = self.store.remember_authorized(req, &self.scope)?;
        if self.hybrid_enabled {
            index_memory(&self.store, &self.embedder, &outcome.memory)?;
        }
        Ok(outcome)
    }

    /// Convenience helper to persist a typed memory in the client's default scope.
    pub fn remember_text(
        &mut self,
        kind: MemoryKind,
        title: Option<&str>,
        content: impl Into<String>,
    ) -> Result<RememberOutcome> {
        self.remember(CreateMemoryRequest {
            kind,
            scope: self.scope.clone(),
            title: title.map(ToString::to_string),
            content: content.into(),
            status: None,
            provenance: Provenance {
                source_kind: SourceKind::AgentInferred,
                agent: Some(AgentIdentity::new(&self.harness)),
                session_id: None,
                event_id: None,
                repository_id: self.scope.repository_id().cloned(),
                commit: None,
                recorded_at: Utc::now(),
            },
            evidence: Vec::new(),
            tags: Vec::new(),
            importance: Importance::Normal,
            confidence: None,
            valid_from: None,
            valid_until: None,
            supersedes: None,
        })
    }

    /// Search memories in the client's authorized scope (uses hybrid RRF if enabled).
    pub fn recall(&self, query: &str, limit: usize) -> Result<SearchResponse> {
        let mut q = SearchQuery::new(query, self.scope.clone());
        q.limit = limit;
        if self.hybrid_enabled {
            search_memories_hybrid(
                &self.store,
                &q,
                &self.embedder,
                &HybridSearchOptions {
                    expand_links: true,
                    record_access: true,
                    ..HybridSearchOptions::default()
                },
            )
        } else {
            search_memories(&self.store, &q)
        }
    }

    /// Search with explicit Stage 3 options (active files, link expansion, access tracking).
    pub fn recall_with_options(
        &self,
        query: &SearchQuery,
        opts: &HybridSearchOptions,
    ) -> Result<SearchResponse> {
        search_memories_hybrid(&self.store, query, &self.embedder, opts)
    }

    /// Assemble a bounded, untrusted-data-framed context package for the current task.
    pub fn context(
        &self,
        task: Option<&str>,
        relevant_files: Vec<String>,
        token_budget: usize,
    ) -> Result<ContextPackage> {
        assemble_context(
            &self.store,
            &ContextRequest {
                authorized_scope: self.scope.clone(),
                query: task.map(ToString::to_string),
                task: task.map(ToString::to_string),
                relevant_files,
                preferred_kinds: Vec::new(),
                token_budget,
                include_checkpoint: true,
                include_handoff: true,
            },
        )
    }

    pub fn checkpoint(&self, req: CreateCheckpointRequest) -> Result<Checkpoint> {
        self.store.create_checkpoint(req)
    }

    pub fn handoff(&self, req: CreateHandoffRequest) -> Result<Handoff> {
        self.store.create_handoff(req)
    }

    pub fn link(&self, from: &MemoryId, to: &MemoryId, relation: &str) -> Result<MemoryLink> {
        self.store.link_memories(from, to, relation, &self.scope)
    }

    pub fn resolve_conflict(&self, id: &ConflictId, status: ConflictStatus) -> Result<()> {
        self.store.resolve_conflict_scoped(id, &self.scope, status)
    }

    pub fn sweep_expired(&mut self, working_ttl_hours: u64) -> Result<SweepReport> {
        self.store
            .sweep_expired_scoped(&self.scope, working_ttl_hours)
    }

    pub fn reindex_embeddings(&self) -> Result<u64> {
        reindex_all(&self.store, &self.embedder)
    }

    pub fn analyze_consolidation(&self, duplicate_threshold: f32) -> Result<ConsolidationReport> {
        analyze_consolidation(
            &self.store,
            &self.scope,
            &self.embedder,
            duplicate_threshold,
        )
    }

    pub fn status(&self) -> Result<StatusSummary> {
        self.store.status_summary(Some(&self.scope))
    }

    pub fn doctor(&self) -> Result<DoctorReport> {
        self.store.doctor()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use brain_core::RepositoryId;

    #[test]
    fn sdk_end_to_end_hybrid_links_and_consolidation() {
        let repo = RepositoryId::parse("repo_sdk_test").unwrap();
        let scope = MemoryScope::Repository {
            workspace_id: None,
            repository_id: repo,
        };
        let mut client = BrainClient::open_in_memory(scope, "custom-agent").unwrap();

        let d1 = client
            .remember_text(
                MemoryKind::Decision,
                Some("Storage Engine"),
                "Use SQLite WAL mode with FTS5 for local storage.",
            )
            .unwrap()
            .memory;
        let d2 = client
            .remember_text(
                MemoryKind::Procedural,
                Some("Backup Procedure"),
                "Checkpoint WAL before copying the database snapshot.",
            )
            .unwrap()
            .memory;

        client.link(&d1.id, &d2.id, "implies").unwrap();

        // Multi-hop link expansion should surface the linked backup procedure!
        let hits = client.recall("SQLite storage engine", 5).unwrap();
        assert!(hits.hits.iter().any(|h| h.memory.id == d1.id));
        assert!(hits.hits.iter().any(|h| h.memory.id == d2.id));

        let ctx = client
            .context(Some("database storage"), vec![], 1000)
            .unwrap();
        assert!(ctx.rendered_text.contains("SQLite WAL mode"));
        assert!(client.doctor().unwrap().ok);
    }
}
