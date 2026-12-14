use std::thread;

use brain_core::{
    AgentIdentity, BrainError, CreateMemoryRequest, EventKind, Importance, IngestEventRequest,
    MemoryKind, MemoryScope, MemoryStatus, Provenance, RepositoryId, ReviseMemoryRequest,
    SourceKind,
};
use brain_store::{BrainStore, ExportFormat, export_memories, import_memories};
use chrono::Utc;
use serde_json::json;
use tempfile::TempDir;

fn make_req(scope: &MemoryScope, kind: MemoryKind, content: &str) -> CreateMemoryRequest {
    CreateMemoryRequest {
        kind,
        scope: scope.clone(),
        title: None,
        content: content.to_string(),
        status: None,
        provenance: Provenance {
            source_kind: SourceKind::UserDeclared,
            agent: Some(AgentIdentity::new("test")),
            session_id: None,
            event_id: None,
            repository_id: scope.repository_id().cloned(),
            commit: None,
            recorded_at: Utc::now(),
        },
        evidence: vec![],
        tags: vec!["core".into()],
        importance: Importance::Normal,
        confidence: None,
        valid_from: None,
        valid_until: None,
        supersedes: None,
    }
}

#[test]
fn persistence_survives_restart_and_deduplicates() {
    let tmp = TempDir::new().unwrap();
    let db = tmp.path().join("brain.db");
    let repo = RepositoryId::parse("repo_persist").unwrap();
    let scope = MemoryScope::Repository {
        workspace_id: None,
        repository_id: repo,
    };

    let mem_id = {
        let mut store = BrainStore::open(&db).unwrap();
        let first = store
            .remember(make_req(
                &scope,
                MemoryKind::Decision,
                "Use SQLite WAL mode.",
            ))
            .unwrap();
        assert!(!first.deduplicated);

        // Exact normalized duplicate returns existing record.
        let dup = store
            .remember(make_req(
                &scope,
                MemoryKind::Decision,
                "  use   sqlite  wal mode. ",
            ))
            .unwrap();
        assert!(dup.deduplicated);
        assert_eq!(dup.memory.id, first.memory.id);
        first.memory.id
    };

    // Reopen in fresh instance
    let store2 = BrainStore::open(&db).unwrap();
    let loaded = store2.get_memory_scoped(&mem_id, &scope).unwrap();
    assert_eq!(loaded.content, "Use SQLite WAL mode.");
    assert!(store2.doctor().unwrap().ok);
}

#[test]
fn revisions_optimistic_concurrency_and_supersession() {
    let mut store = BrainStore::open_in_memory().unwrap();
    let repo = RepositoryId::parse("repo_rev").unwrap();
    let scope = MemoryScope::Repository {
        workspace_id: None,
        repository_id: repo,
    };

    let m1 = store
        .remember(make_req(&scope, MemoryKind::Decision, "Initial plan"))
        .unwrap()
        .memory;
    assert_eq!(m1.revision, 1);

    let m1_v2 = store
        .revise_memory(ReviseMemoryRequest {
            memory_id: m1.id.clone(),
            expected_revision: Some(1),
            title: Some("Updated plan".into()),
            content: Some("Refined plan".into()),
            status: None,
            tags: None,
            importance: None,
            reason: Some("clarified".into()),
        })
        .unwrap();
    assert_eq!(m1_v2.revision, 2);

    // Stale expected_revision must fail with RevisionConflict.
    let err = store
        .revise_memory(ReviseMemoryRequest {
            memory_id: m1.id.clone(),
            expected_revision: Some(1),
            title: None,
            content: Some("Stale overwrite".into()),
            status: None,
            tags: None,
            importance: None,
            reason: None,
        })
        .unwrap_err();
    assert!(matches!(err, BrainError::RevisionConflict { .. }));

    // Supersede m1 with m2.
    let mut req2 = make_req(&scope, MemoryKind::Decision, "Final architecture");
    req2.supersedes = Some(m1.id.clone());
    let m2 = store.remember(req2).unwrap().memory;

    let reloaded_m1 = store.get_memory(&m1.id).unwrap();
    assert_eq!(reloaded_m1.status, MemoryStatus::Superseded);
    assert_eq!(reloaded_m1.superseded_by, Some(m2.id));

    let hist = store.memory_history(&m1.id).unwrap();
    assert_eq!(hist.len(), 3);
    assert!(store.doctor().unwrap().fts_in_sync);
}

#[test]
fn forget_updates_fts_and_enforces_scope() {
    let mut store = BrainStore::open_in_memory().unwrap();
    let repo_a = RepositoryId::parse("repo_fa").unwrap();
    let repo_b = RepositoryId::parse("repo_fb").unwrap();
    let scope_a = MemoryScope::Repository {
        workspace_id: None,
        repository_id: repo_a,
    };
    let scope_b = MemoryScope::Repository {
        workspace_id: None,
        repository_id: repo_b,
    };

    let mem = store
        .remember(make_req(&scope_a, MemoryKind::Semantic, "Fact A"))
        .unwrap()
        .memory;

    // Repo B cannot delete Repo A's memory.
    let err = store
        .forget_memory(&mem.id, &scope_b, false, None)
        .unwrap_err();
    assert!(matches!(err, BrainError::ScopeDenied(_)));

    // Repo A can retract it, keeping FTS in sync.
    store
        .forget_memory(&mem.id, &scope_a, false, Some("obsolete"))
        .unwrap();
    assert_eq!(
        store.get_memory(&mem.id).unwrap().status,
        MemoryStatus::Retracted
    );
    assert!(store.doctor().unwrap().fts_in_sync);

    // Physical purge removes row completely.
    store.forget_memory(&mem.id, &scope_a, true, None).unwrap();
    assert!(matches!(
        store.get_memory(&mem.id),
        Err(BrainError::NotFound(_))
    ));
    assert!(store.doctor().unwrap().fts_in_sync);
}

#[test]
fn export_import_roundtrip_and_scope_escalation_blocked() {
    let mut src = BrainStore::open_in_memory().unwrap();
    let repo_a = RepositoryId::parse("repo_exp_a").unwrap();
    let repo_b = RepositoryId::parse("repo_exp_b").unwrap();
    let scope_a = MemoryScope::Repository {
        workspace_id: None,
        repository_id: repo_a,
    };
    let scope_b = MemoryScope::Repository {
        workspace_id: None,
        repository_id: repo_b,
    };

    src.remember(make_req(
        &scope_a,
        MemoryKind::Decision,
        "Exported decision",
    ))
    .unwrap();

    let jsonl = export_memories(&src, &scope_a, false, ExportFormat::Jsonl).unwrap();
    let md = export_memories(&src, &scope_a, false, ExportFormat::Markdown).unwrap();
    assert!(md.contains("Exported decision"));

    // Importing Repo A records into Repo B must be rejected atomically.
    let mut dst = BrainStore::open_in_memory().unwrap();
    let err = import_memories(&mut dst, &jsonl, ExportFormat::Jsonl, &scope_b).unwrap_err();
    assert!(matches!(err, BrainError::ScopeDenied(_)));
    assert_eq!(dst.status_summary(None).unwrap().total_memories, 0);

    // Importing into authorized scope A succeeds and deduplicates on repeat.
    let rep1 = import_memories(&mut dst, &jsonl, ExportFormat::Jsonl, &scope_a).unwrap();
    assert_eq!(rep1.imported, 1);
    let rep2 = import_memories(&mut dst, &jsonl, ExportFormat::Jsonl, &scope_a).unwrap();
    assert_eq!(rep2.imported, 0);
    assert_eq!(rep2.deduplicated, 1);
}

#[test]
fn event_ingestion_is_idempotent_and_extracts_negative_knowledge() {
    let mut store = BrainStore::open_in_memory().unwrap();
    let scope = MemoryScope::Global;

    let req = IngestEventRequest {
        kind: EventKind::TestExecuted,
        source: AgentIdentity::new("claude-code"),
        session_id: None,
        scope: scope.clone(),
        idempotency_key: Some("evt-key-001".into()),
        timestamp: None,
        payload: json!({
            "test": "concurrent_wal_writes",
            "passed": false,
            "summary": "Failed with key sk-proj-SYNTHETIC0123456789abcdefghij"
        }),
    };

    let first = store.ingest_event(req.clone()).unwrap();
    assert!(!first.duplicate);
    assert_eq!(first.extracted_memories.len(), 1);
    let mem = store.get_memory(&first.extracted_memories[0]).unwrap();
    assert_eq!(mem.kind, MemoryKind::Negative);
    assert!(!mem.content.contains("SYNTHETIC0123456789"));

    // Replaying identical event does not duplicate memories.
    let second = store.ingest_event(req).unwrap();
    assert!(second.duplicate);
    assert_eq!(second.extracted_memories.len(), 0);
}

#[test]
fn concurrent_multithread_writes_preserve_sqlite_integrity() {
    let tmp = TempDir::new().unwrap();
    let db = tmp.path().join("concurrent.db");
    let repo = RepositoryId::parse("repo_conc").unwrap();

    // Initialize once before spawning writers.
    let _ = BrainStore::open(&db).unwrap();

    let mut handles = Vec::new();
    for t in 0..6 {
        let db_path = db.clone();
        let r = repo.clone();
        handles.push(thread::spawn(move || {
            let mut store = BrainStore::open(&db_path).unwrap();
            let scope = MemoryScope::Repository {
                workspace_id: None,
                repository_id: r,
            };
            for i in 0..10 {
                store
                    .remember(make_req(
                        &scope,
                        MemoryKind::Semantic,
                        &format!("Thread {t} memory item {i}"),
                    ))
                    .unwrap();
            }
        }));
    }

    for h in handles {
        h.join().unwrap();
    }

    let final_store = BrainStore::open(&db).unwrap();
    assert_eq!(final_store.status_summary(None).unwrap().total_memories, 60);
    assert!(final_store.doctor().unwrap().ok);
}
