use brain_core::{
    AgentIdentity, BrainError, EventKind, IngestEventRequest, MemoryScope, RepositoryId, SessionId,
};
use brain_store::BrainStore;
use chrono::Utc;
use serde_json::json;

fn ingest(
    store: &mut BrainStore,
    scope: &MemoryScope,
    session_id: Option<&str>,
    kind: EventKind,
    payload: serde_json::Value,
) {
    store
        .ingest_event(IngestEventRequest {
            kind,
            source: AgentIdentity::new("bitter-lesson-test"),
            session_id: session_id.map(|s| SessionId::parse(s).unwrap()),
            scope: scope.clone(),
            idempotency_key: None,
            timestamp: Some(Utc::now()),
            payload,
        })
        .unwrap();
}

#[test]
fn l2_event_log_describe_fts_window_and_sandboxed_sql_work_with_strict_isolation() {
    let mut store = BrainStore::open_in_memory().unwrap();
    let repo_a = RepositoryId::parse("repo_bl_a").unwrap();
    let repo_b = RepositoryId::parse("repo_bl_b").unwrap();
    let scope_a = MemoryScope::Repository {
        workspace_id: None,
        repository_id: repo_a,
    };
    let scope_b = MemoryScope::Repository {
        workspace_id: None,
        repository_id: repo_b,
    };

    ingest(
        &mut store,
        &scope_a,
        Some("ses_alpha1"),
        EventKind::ToolExecuted,
        json!({ "table": "items_g2", "column": "prc_usd", "note": "initial schema" }),
    );
    ingest(
        &mut store,
        &scope_a,
        Some("ses_alpha1"),
        EventKind::DecisionRecorded,
        json!({ "table": "items_g2", "column": "prc_v2", "note": "post-migration electronics price column" }),
    );
    ingest(
        &mut store,
        &scope_b,
        Some("ses_beta1"),
        EventKind::ToolExecuted,
        json!({ "secret_repo_b": "classified_beta_marker", "column": "prc_v2" }),
    );

    // 1. Describe events in Repo A only sees Repo A's 2 events.
    let desc_a = store.describe_events(&scope_a).unwrap();
    assert_eq!(desc_a.total_events, 2);
    assert_eq!(desc_a.min_seq, Some(1));
    assert_eq!(desc_a.max_seq, Some(2));

    // 2. FTS5 search over L2 event log returns high-scent snippet with seq=2 and zero Repo B leaks.
    let hits = store
        .search_events(&scope_a, "prc_v2 electronics", 10)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].seq, 2);
    assert!(hits[0].snippet.contains("prc_v2"));

    // 3. Verbatim window read from seq 1..=10 in Repo A excludes Repo B's seq 3.
    let window = store
        .read_event_window(&scope_a, 1, 10, Some("ses_alpha1"), 50)
        .unwrap();
    assert_eq!(window.len(), 2);
    assert!(
        window
            .iter()
            .all(|e| e.scope_key == scope_a.canonical_key())
    );

    // 4. Sandboxed read-only SQL query supports json_extract & aggregates and NEVER sees Repo B.
    let sql_res = store
        .query_events_readonly(
            &scope_a,
            "SELECT seq, json_extract(payload_json, '$.column') AS col FROM events WHERE seq >= 1 ORDER BY seq ASC",
            50,
        )
        .unwrap();
    assert_eq!(sql_res.row_count, 2);
    assert_eq!(sql_res.rows[0][1], json!("prc_usd"));
    assert_eq!(sql_res.rows[1][1], json!("prc_v2"));

    let leak_check = store
        .query_events_readonly(
            &scope_a,
            "SELECT COUNT(*) FROM events WHERE payload_json LIKE '%classified_beta_marker%'",
            10,
        )
        .unwrap();
    assert_eq!(leak_check.rows[0][0], json!(0));

    // 5. Mutating or multi-statement SQL is strictly rejected.
    for bad_sql in [
        "DELETE FROM events",
        "DROP TABLE events",
        "PRAGMA table_info(events)",
        "SELECT 1; DROP TABLE events",
        "UPDATE events SET kind = 'hacked'",
    ] {
        let err = store
            .query_events_readonly(&scope_a, bad_sql, 10)
            .unwrap_err();
        assert!(matches!(err, BrainError::Validation(_)));
    }

    // 6. Adversarial SQL DoS & authorizer regressions:
    let started = std::time::Instant::now();
    let cte_res = store.query_events_readonly(
        &scope_a,
        "WITH RECURSIVE cnt(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM cnt) SELECT count(*) FROM cnt",
        10,
    );
    assert!(cte_res.is_err(), "runaway recursive CTE must be aborted");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "runaway CTE took too long: {:?}",
        started.elapsed()
    );

    assert!(
        store
            .query_events_readonly(&scope_a, "SELECT zeroblob(100000000)", 5)
            .is_err()
    );
    assert!(
        store
            .query_events_readonly(&scope_a, "SELECT randomblob(1000000)", 5)
            .is_err()
    );
    assert!(
        store
            .query_events_readonly(&scope_a, "SELECT load_extension('evil')", 5)
            .is_err()
    );

    let nested = format!("SELECT 1{}", "+1".repeat(60));
    assert!(store.query_events_readonly(&scope_a, &nested, 5).is_err());

    let huge = format!("SELECT '{}'", "a".repeat(5000));
    assert!(store.query_events_readonly(&scope_a, &huge, 5).is_err());
}

#[test]
fn l0_hot_cache_and_l1_notes_and_episodes_work_with_invalidation_and_scope_checks() {
    let mut store = BrainStore::open_in_memory().unwrap();
    let repo_a = RepositoryId::parse("repo_l0_a").unwrap();
    let repo_b = RepositoryId::parse("repo_l0_b").unwrap();
    let scope_a = MemoryScope::Repository {
        workspace_id: None,
        repository_id: repo_a,
    };
    let scope_b = MemoryScope::Repository {
        workspace_id: None,
        repository_id: repo_b,
    };

    ingest(
        &mut store,
        &scope_a,
        Some("ses_s1"),
        EventKind::ToolExecuted,
        json!({ "location": "London" }),
    );
    ingest(
        &mut store,
        &scope_a,
        Some("ses_s1"),
        EventKind::ToolExecuted,
        json!({ "location": "Lisbon" }),
    );

    // L0 hot cache set + provenance refs + invalidation on contradicting event
    let entry = store
        .hot_cache_set(&scope_a, "user_location", "London", vec![1])
        .unwrap();
    assert_eq!(entry.source_event_seqs, vec![1]);
    assert_eq!(store.hot_cache_list(&scope_a, false, 10).unwrap().len(), 1);
    assert_eq!(store.hot_cache_list(&scope_b, false, 10).unwrap().len(), 0);

    assert!(
        store
            .hot_cache_invalidate(&scope_a, "user_location", Some(2))
            .unwrap()
    );
    assert_eq!(store.hot_cache_list(&scope_a, false, 10).unwrap().len(), 0);
    let all = store.hot_cache_list(&scope_a, true, 10).unwrap();
    assert_eq!(all[0].invalidated_by_seq, Some(2));

    // Re-materializing updates value and clears invalidation.
    store
        .hot_cache_set(&scope_a, "user_location", "Lisbon (Europe/Lisbon)", vec![2])
        .unwrap();
    let active = store.hot_cache_list(&scope_a, false, 10).unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].value, "Lisbon (Europe/Lisbon)");

    // L1 episode summary + event notes
    let ep = store
        .upsert_session_episode(&scope_a, "ses_s1", "User relocated from London to Lisbon")
        .unwrap();
    assert_eq!(ep.first_seq, 1);
    assert_eq!(ep.last_seq, 2);
    assert_eq!(ep.event_count, 2);

    let note = store
        .attach_event_note(&scope_a, 2, "Confirmed Lisbon move", "codex")
        .unwrap();
    assert_eq!(note.event_seq, 2);
    assert_eq!(
        store
            .list_event_notes(&scope_a, Some(1), Some(2), 10)
            .unwrap()
            .len(),
        1
    );

    // Repo B cannot attach a note to Repo A's event seq.
    let err = store
        .attach_event_note(&scope_b, 2, "unauthorized", "attacker")
        .unwrap_err();
    assert!(matches!(err, BrainError::ScopeDenied(_)));
}

#[test]
fn privacy_deletion_and_secret_redaction_hold_across_l0_l1_l2_and_embeddings() {
    let mut store = BrainStore::open_in_memory().unwrap();
    let scope_a = MemoryScope::Repository {
        workspace_id: None,
        repository_id: RepositoryId::parse("repo_priv_a").unwrap(),
    };
    let scope_b = MemoryScope::Repository {
        workspace_id: None,
        repository_id: RepositoryId::parse("repo_priv_b").unwrap(),
    };

    let fake_key = "sk-proj-abcdefghijklmnopqrstuvwxyz1234567890";
    ingest(
        &mut store,
        &scope_a,
        Some("ses_priv"),
        EventKind::ToolExecuted,
        json!({ "note": format!("leaked {fake_key} in output") }),
    );
    let evs = store.read_event_window(&scope_a, 1, 10, None, 10).unwrap();
    assert!(!evs[0].payload.to_string().contains(fake_key));

    let cached = store
        .hot_cache_set(
            &scope_a,
            "api_token_hint",
            &format!("key={fake_key}"),
            vec![1],
        )
        .unwrap();
    assert!(!cached.value.contains(fake_key));

    let note = store
        .attach_event_note(&scope_a, 1, &format!("saw {fake_key}"), "agent")
        .unwrap();
    assert!(!note.note.contains(fake_key));

    let ep = store
        .upsert_session_episode(&scope_a, "ses_priv", &format!("session saw {fake_key}"))
        .unwrap();
    assert!(!ep.episode_summary.as_deref().unwrap().contains(fake_key));

    assert!(matches!(
        store.purge_event_scoped(1, &scope_b),
        Err(BrainError::ScopeDenied(_))
    ));
    assert!(store.purge_event_scoped(1, &scope_a).unwrap());
    assert!(
        store
            .read_event_window(&scope_a, 1, 10, None, 10)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .search_events(&scope_a, "leaked", 10)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .list_event_notes(&scope_a, None, None, 10)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .hot_cache_list(&scope_a, false, 10)
            .unwrap()
            .is_empty()
    );
}
