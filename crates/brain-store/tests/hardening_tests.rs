use brain_core::{
    AgentIdentity, BrainError, ConflictStatus, CreateMemoryRequest, EventKind, Importance,
    IngestEventRequest, MemoryKind, MemoryScope, MemoryStatus, Provenance, RepositoryId,
    ReviseMemoryRequest, SourceKind,
};
use brain_store::{BrainStore, ExportFormat, export_memories, import_memories};
use chrono::{Duration, Utc};
use proptest::prelude::*;
use serde_json::json;
use tempfile::TempDir;

fn req_for(scope: &MemoryScope, kind: MemoryKind, content: &str) -> CreateMemoryRequest {
    CreateMemoryRequest {
        kind,
        scope: scope.clone(),
        title: None,
        content: content.to_string(),
        status: None,
        provenance: Provenance {
            source_kind: SourceKind::UserDeclared,
            agent: Some(AgentIdentity::new("hardening-test")),
            session_id: None,
            event_id: None,
            repository_id: scope.repository_id().cloned(),
            commit: None,
            recorded_at: Utc::now(),
        },
        evidence: Vec::new(),
        tags: vec!["hardening".into()],
        importance: Importance::Normal,
        confidence: None,
        valid_from: None,
        valid_until: None,
        supersedes: None,
    }
}

#[test]
fn sweep_expired_enforces_valid_until_and_keeps_fts_synced() {
    let mut store = BrainStore::open_in_memory().unwrap();
    let repo = RepositoryId::parse("repo_ttl").unwrap();
    let scope = MemoryScope::Repository {
        workspace_id: None,
        repository_id: repo,
    };

    let mut expired_req = req_for(&scope, MemoryKind::Semantic, "Temporary feature flag");
    expired_req.valid_until = Some(Utc::now() - Duration::hours(1));
    let expired_mem = store.remember(expired_req).unwrap().memory;

    let live_mem = store
        .remember(req_for(
            &scope,
            MemoryKind::Decision,
            "Permanent SQLite WAL",
        ))
        .unwrap()
        .memory;

    let report = store.sweep_expired(168).unwrap();
    assert_eq!(report.expired_valid_until, 1);
    assert_eq!(report.total_expired, 1);

    assert_eq!(
        store.get_memory(&expired_mem.id).unwrap().status,
        MemoryStatus::Expired
    );
    assert_eq!(
        store.get_memory(&live_mem.id).unwrap().status,
        MemoryStatus::Verified
    );
    assert!(store.doctor().unwrap().fts_in_sync);
}

#[test]
fn doctor_repair_rebuilds_corrupted_fts_index() {
    let mut store = BrainStore::open_in_memory().unwrap();
    let repo = RepositoryId::parse("repo_repair").unwrap();
    let scope = MemoryScope::Repository {
        workspace_id: None,
        repository_id: repo,
    };
    store
        .remember(req_for(&scope, MemoryKind::Decision, "Use FTS5 repair"))
        .unwrap();

    // Simulate out-of-sync FTS table.
    store
        .connection()
        .execute("DELETE FROM memories_fts", [])
        .unwrap();
    assert!(!store.doctor().unwrap().fts_in_sync);

    let reindexed = store.repair_fts().unwrap();
    assert_eq!(reindexed, 1);
    assert!(store.doctor().unwrap().ok);
}

#[test]
fn newer_schema_version_fails_safely_without_resetting_database() {
    let tmp = TempDir::new().unwrap();
    let db = tmp.path().join("future.db");
    {
        let mut store = BrainStore::open(&db).unwrap();
        store
            .remember(req_for(
                &MemoryScope::Global,
                MemoryKind::Preference,
                "Preserve my data",
            ))
            .unwrap();
        store
            .connection()
            .execute(
                "INSERT INTO schema_migrations (version, name, applied_at) VALUES (999, 'future', '2030-01-01T00:00:00Z')",
                [],
            )
            .unwrap();
    }

    let err = BrainStore::open(&db)
        .err()
        .expect("expected migration error");
    assert!(matches!(err, BrainError::Migration(_)));

    // Verify existing data was NOT deleted or reset.
    let raw_conn = rusqlite::Connection::open(&db).unwrap();
    let count: i64 = raw_conn
        .query_row("SELECT COUNT(*) FROM memories", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn contradiction_detection_and_scoped_resolution_work() {
    let mut store = BrainStore::open_in_memory().unwrap();
    let repo_a = RepositoryId::parse("repo_ca").unwrap();
    let repo_b = RepositoryId::parse("repo_cb").unwrap();
    let scope_a = MemoryScope::Repository {
        workspace_id: None,
        repository_id: repo_a,
    };
    let scope_b = MemoryScope::Repository {
        workspace_id: None,
        repository_id: repo_b,
    };

    let mut r1 = req_for(
        &scope_a,
        MemoryKind::Decision,
        "Use Redis cache for session tokens across workers.",
    );
    r1.title = Some("Session caching".into());
    let m1 = store.remember(r1).unwrap().memory;

    let mut r2 = req_for(
        &scope_a,
        MemoryKind::Decision,
        "Do not use Redis cache for session tokens across workers.",
    );
    r2.title = Some("Session caching".into());
    let m2 = store.remember(r2).unwrap().memory;

    let candidates = store.detect_contradiction_candidates(&m2).unwrap();
    assert!(candidates.contains(&m1.id));

    let conflict = store
        .record_conflict(&m1.id, &m2.id, "Redis caching contradiction")
        .unwrap();

    // Unrelated Repo B cannot resolve Repo A's conflict.
    let err = store
        .resolve_conflict_scoped(&conflict.id, &scope_b, ConflictStatus::Resolved)
        .unwrap_err();
    assert!(matches!(err, BrainError::ScopeDenied(_)));

    // Authorized Repo A can resolve it.
    store
        .resolve_conflict_scoped(&conflict.id, &scope_a, ConflictStatus::Resolved)
        .unwrap();
    assert_eq!(store.list_conflicts(&scope_a, true).unwrap().len(), 0);
}

#[test]
fn malicious_import_payloads_rejected_without_partial_writes() {
    let mut store = BrainStore::open_in_memory().unwrap();
    let scope = MemoryScope::Global;
    let malicious = "{not valid json}\n";
    let err = import_memories(&mut store, malicious, ExportFormat::Jsonl, &scope).unwrap_err();
    assert!(matches!(
        err,
        BrainError::Serialization(_) | BrainError::Validation(_)
    ));
    assert_eq!(store.status_summary(None).unwrap().total_memories, 0);
}

proptest! {
    #[test]
    fn prop_revisions_are_strictly_monotonic(updates in prop::collection::vec("[a-zA-Z0-9 ]{5,40}", 1..8)) {
        let mut store = BrainStore::open_in_memory().unwrap();
        let mem = store
            .remember(req_for(&MemoryScope::Global, MemoryKind::Semantic, "initial content"))
            .unwrap()
            .memory;
        let mut prev_rev = mem.revision;
        for text in updates {
            let next = store
                .revise_memory(ReviseMemoryRequest {
                    memory_id: mem.id.clone(),
                    expected_revision: Some(prev_rev),
                    title: None,
                    content: Some(text),
                    status: None,
                    tags: None,
                    importance: None,
                    reason: None,
                })
                .unwrap();
            prop_assert!(next.revision > prev_rev);
            prev_rev = next.revision;
        }
        let hist = store.memory_history(&mem.id).unwrap();
        prop_assert_eq!(hist.len() as u64, prev_rev);
    }

    #[test]
    fn prop_export_import_roundtrip_preserves_content(content in "[a-zA-Z0-9 ]{6,80}") {
        let mut src = BrainStore::open_in_memory().unwrap();
        let trimmed = content.trim().to_string();
        prop_assume!(!trimmed.is_empty());
        src.remember(req_for(&MemoryScope::Global, MemoryKind::Semantic, &trimmed))
            .unwrap();
        let exported = export_memories(&src, &MemoryScope::Global, false, ExportFormat::Jsonl).unwrap();

        let mut dst = BrainStore::open_in_memory().unwrap();
        let rep = import_memories(&mut dst, &exported, ExportFormat::Jsonl, &MemoryScope::Global).unwrap();
        prop_assert_eq!(rep.imported, 1);
        let listed = dst.list_memories(&MemoryScope::Global, false, 10, 0).unwrap();
        prop_assert_eq!(listed.len(), 1);
        prop_assert_eq!(listed[0].content.as_str(), trimmed.as_str());
    }

    #[test]
    fn prop_event_ingestion_idempotent(key in "[a-z0-9_-]{4,24}") {
        let mut store = BrainStore::open_in_memory().unwrap();
        let ev = IngestEventRequest {
            kind: EventKind::TestExecuted,
            source: AgentIdentity::new("proptest"),
            session_id: None,
            scope: MemoryScope::Global,
            idempotency_key: Some(key),
            timestamp: Some(Utc::now()),
            payload: json!({ "test": "t1", "passed": false, "summary": "failed assertion" }),
        };
        let first = store.ingest_event(ev.clone()).unwrap();
        let second = store.ingest_event(ev).unwrap();
        prop_assert!(!first.duplicate);
        prop_assert!(second.duplicate);
        prop_assert_eq!(second.extracted_memories.len(), 0);
    }
}

#[test]
fn bundled_sqlite_meets_security_patch_floor() {
    assert!(
        rusqlite::version_number() >= 3_054_000,
        "bundled SQLite must include the fix for RUSTSEC-2026-0459"
    );
}
