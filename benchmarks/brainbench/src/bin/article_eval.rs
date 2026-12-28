//! Isolated, synthetic article evaluation. Never opens the user's default database.
use brain_core::{
    AgentIdentity, CreateMemoryRequest, EventKind, Importance, IngestEventRequest, MemoryId,
    MemoryKind, MemoryScope, MemoryStatus, Provenance, RepositoryId, ReviseMemoryRequest,
    SourceKind,
};
use brain_embeddings::{LocalHashEmbedder, reindex_all, semantic_search_scoped};
use brain_retrieval::{
    ContextRequest, HybridSearchOptions, SearchQuery, assemble_context, search_memories,
    search_memories_hybrid,
};
use brain_store::BrainStore;
use chrono::{Duration, Utc};
use serde_json::{Value, json};
use std::{path::Path, time::Instant};

fn scope(n: usize) -> MemoryScope {
    MemoryScope::Repository {
        workspace_id: None,
        repository_id: RepositoryId::parse(format!("repo_eval_{n}")).unwrap(),
    }
}
fn req(s: MemoryScope, content: String) -> CreateMemoryRequest {
    CreateMemoryRequest {
        kind: MemoryKind::Semantic,
        scope: s,
        title: None,
        content,
        status: None,
        provenance: Provenance {
            source_kind: SourceKind::ToolObserved,
            agent: Some(AgentIdentity::new("offline-eval")),
            session_id: None,
            event_id: None,
            repository_id: None,
            commit: None,
            recorded_at: Utc::now(),
        },
        evidence: vec![],
        tags: vec![],
        importance: Importance::Normal,
        confidence: None,
        valid_from: None,
        valid_until: None,
        supersedes: None,
    }
}
fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}
fn context(s: &BrainStore, q: &str) -> brain_retrieval::ContextPackage {
    assemble_context(
        s,
        &ContextRequest {
            authorized_scope: scope(0),
            query: Some(q.into()),
            task: None,
            relevant_files: vec![],
            preferred_kinds: vec![],
            token_budget: 2000,
            include_checkpoint: true,
            include_handoff: true,
        },
    )
    .unwrap()
}
const TOPICS: [&str; 8] = [
    "sqlite wal transaction contention",
    "mcp protocol message validation",
    "git branch worktree isolation",
    "checkpoint context token budget",
    "cache invalidation event provenance",
    "rounding settlement integer arithmetic",
    "schema migration database backup",
    "redaction credentials export privacy",
];
fn scale(count: usize, seed: u64) -> Value {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("scale.db");
    let mut store = BrainStore::open(&db).unwrap();
    let mut state = seed;
    let mut insert = Vec::new();
    let start = Instant::now();
    for i in 0..count {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let topic = ((state >> 32) % 8) as usize;
        let project = ((state >> 40) % 5) as usize;
        let mut r = req(
            scope(project),
            format!(
                "Record {i}. {}. Related investigation: {}. Constraint {} remains under review; implementation variant {} requires tests before release.",
                TOPICS[topic],
                TOPICS[(topic + 1 + (i % 3)) % 8],
                i % 97,
                i % 17
            ),
        );
        r.kind = [
            MemoryKind::Decision,
            MemoryKind::Negative,
            MemoryKind::Semantic,
            MemoryKind::Procedural,
            MemoryKind::Working,
        ][i % 5];
        r.status = Some(if i % 19 == 0 {
            MemoryStatus::Retracted
        } else if i % 23 == 0 {
            MemoryStatus::Expired
        } else if i % 13 == 0 {
            MemoryStatus::Disputed
        } else {
            MemoryStatus::Active
        });
        r.importance = [Importance::Low, Importance::Normal, Importance::High][i % 3];
        let started = Instant::now();
        store.remember(r).unwrap();
        insert.push(ms(started));
    }
    let ingestion_ms = ms(start);
    let mut warm = Vec::new();
    let mut ctx = Vec::new();
    let mut tokens = Vec::new();
    let mut violations = 0;
    for query_text in TOPICS {
        search_memories(&store, &SearchQuery::new(query_text, scope(0))).unwrap();
    }
    for i in 0..160 {
        let query_text = TOPICS[i % 8];
        let started = Instant::now();
        let res = search_memories(&store, &SearchQuery::new(query_text, scope(0))).unwrap();
        warm.push(ms(started));
        violations += res
            .hits
            .iter()
            .filter(|h| !scope(0).can_read(&h.memory.scope) || !h.memory.status.is_current())
            .count();
        if i < 40 {
            let started = Instant::now();
            let package = context(&store, query_text);
            ctx.push(ms(started));
            tokens.push(package.estimated_tokens);
            assert!(package.estimated_tokens <= 2000);
        }
    }
    drop(store); // Closing the last connection checkpoints the WAL. OS page cache is not purged.
    let bytes = std::fs::metadata(&db).unwrap().len();
    let mut reopened = Vec::new();
    let mut open_ms = Vec::new();
    for i in 0..16 {
        let started = Instant::now();
        let store = BrainStore::open(&db).unwrap();
        open_ms.push(ms(started));
        let started = Instant::now();
        search_memories(&store, &SearchQuery::new(TOPICS[i % 8], scope(0))).unwrap();
        reopened.push(ms(started));
    }
    json!({"count":count,"seed":seed,"database_bytes_checkpointed":bytes,"ingestion_ms":ingestion_ms,"insert_ms":insert,"warm_search_ms":warm,"context_ms":ctx,"context_estimated_tokens":tokens,"reopened_search_ms":reopened,"open_ms":open_ms,"returned_scope_or_status_violations":violations})
}
fn worker(db: &Path, role: &str, id: usize, operations: usize, gate: &Path) -> Value {
    let mut s = BrainStore::open(db).unwrap();
    std::fs::write(gate.with_extension(format!("ready{id}")), "ready").unwrap();
    while !gate.exists() {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let start = Instant::now();
    let mut latency = Vec::new();
    let mut errors = Vec::new();
    let mut successes = 0;
    for i in 0..operations {
        let t = Instant::now();
        let result = if role == "write" {
            s.remember(req(
                scope(0),
                format!("worker {id} record {i}: sqlite wal transaction contention"),
            ))
            .map(|_| ())
        } else {
            search_memories(&s, &SearchQuery::new("sqlite transaction", scope(0))).map(|_| ())
        };
        latency.push(ms(t));
        match result {
            Ok(()) => successes += 1,
            Err(e) => errors.push(e.to_string()),
        }
    }
    json!({"role":role,"id":id,"operations":operations,"successes":successes,"latency_ms":latency,"errors":errors,"elapsed_ms":ms(start)})
}
fn lifecycle() -> Value {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("lifecycle.db");
    let mut s = BrainStore::open(&db).unwrap();
    let old = s
        .remember(req(scope(0), "supersession old storage choice".into()))
        .unwrap()
        .memory;
    let mut r = req(scope(0), "supersession new storage choice".into());
    r.supersedes = Some(old.id.clone());
    let new = s.remember(r).unwrap().memory;
    let superseded_excluded = !search_memories(&s, &SearchQuery::new("supersession", scope(0)))
        .unwrap()
        .hits
        .iter()
        .any(|h| h.memory.id == old.id);
    for revision in 1..=20 {
        s.revise_memory(ReviseMemoryRequest {
            memory_id: new.id.clone(),
            expected_revision: Some(revision),
            title: None,
            content: Some(format!("supersession revision {revision}")),
            status: None,
            tags: None,
            importance: None,
            reason: Some("synthetic revision".into()),
        })
        .unwrap();
    }
    let history = s.memory_history(&new.id).unwrap().len();
    let mut expired = req(scope(0), "expiration deadline fixture".into());
    expired.valid_until = Some(Utc::now() - Duration::seconds(1));
    s.remember(expired).unwrap();
    let before = search_memories(&s, &SearchQuery::new("expiration", scope(0)))
        .unwrap()
        .hits
        .len();
    s.sweep_expired(24).unwrap();
    let after = search_memories(&s, &SearchQuery::new("expiration", scope(0)))
        .unwrap()
        .hits
        .len();
    s.forget_memory(&new.id, &scope(0), false, None).unwrap();
    let retracted_excluded = search_memories(&s, &SearchQuery::new("supersession", scope(0)))
        .unwrap()
        .hits
        .is_empty();
    let a = s
        .remember(req(scope(0), "contradiction use sqlite".into()))
        .unwrap()
        .memory;
    let b = s
        .remember(req(scope(0), "contradiction avoid sqlite".into()))
        .unwrap()
        .memory;
    s.record_conflict(&a.id, &b.id, "synthetic conflict")
        .unwrap();
    s.hot_cache_set(&scope(0), "price", "old", vec![]).unwrap();
    s.ingest_event(IngestEventRequest {
        kind: EventKind::TestExecuted,
        source: AgentIdentity::new("offline-eval"),
        session_id: None,
        scope: scope(0),
        idempotency_key: Some("evidence-change".into()),
        timestamp: None,
        payload: json!({"price":"new"}),
    })
    .unwrap();
    let cache_survives_evidence_change =
        !s.hot_cache_list(&scope(0), false, 10).unwrap().is_empty();
    s.hot_cache_invalidate(&scope(0), "price", None).unwrap();
    let invalidated = s.hot_cache_list(&scope(0), false, 10).unwrap().is_empty();
    for i in 0..100 {
        s.remember(req(
            scope(1),
            format!("needle exact relevant forbidden {i}"),
        ))
        .unwrap();
    }
    s.remember(req(scope(0), "needle authorized weaker match".into()))
        .unwrap();
    let hits = search_memories(
        &s,
        &SearchQuery::new("needle exact relevant forbidden", scope(0)),
    )
    .unwrap();
    let leaked = hits
        .hits
        .iter()
        .filter(|h| !scope(0).can_read(&h.memory.scope))
        .count();
    drop(s);
    let s = BrainStore::open(&db).unwrap();
    json!({"superseded_excluded":superseded_excluded,"revision_history_length":history,"deadline_hits_before_sweep":before,"deadline_hits_after_sweep":after,"retracted_excluded":retracted_excluded,"conflicts_after_reopen":s.list_conflicts(&scope(0),true).unwrap().len(),"cache_survives_evidence_change":cache_survives_evidence_change,"explicit_cache_invalidation":invalidated,"unauthorized_distractors":100,"scope_violations":leaked,"authorized_needle_returned":hits.hits.iter().any(|h|h.memory.content.contains("authorized")),"doctor":s.doctor().unwrap()})
}
fn quality() -> Value {
    let mut s = BrainStore::open_in_memory().unwrap();
    let mut labels = Vec::new();
    // Each topic has a decision and a linked procedure; distractors share vocabulary.
    let cases = [
        (
            "sqlite writer contention",
            "Serialize writers with SQLite WAL and a bounded busy timeout.",
            "Retry a rejected transaction after checking its revision.",
        ),
        (
            "rounding integer settlement",
            "Use integer basis points with half to even rounding for settlement.",
            "Exercise ties and negative amounts in property tests.",
        ),
        (
            "cache stale evidence",
            "Invalidate cache entries when their recorded source evidence changes.",
            "Read the referenced event sequence before refreshing materialized values.",
        ),
        (
            "git branch isolation",
            "Filter branch memory by authorized repository ancestors before ranking.",
            "Inspect the common Git directory for linked worktree identity.",
        ),
        (
            "mcp protocol validation",
            "Validate MCP tool arguments before committing a memory record.",
            "Reject malformed messages while keeping the stdio process usable.",
        ),
        (
            "checkpoint next action",
            "Store the next action with the task checkpoint at session end.",
            "Resume the unfinished implementation using its recorded constraints.",
        ),
    ];
    for (i, (q, decision, procedure)) in cases.iter().enumerate() {
        let a = s
            .remember(req(scope(0), decision.to_string()))
            .unwrap()
            .memory;
        let b = s
            .remember(req(scope(0), procedure.to_string()))
            .unwrap()
            .memory;
        s.link_memories(&a.id, &b.id, "requires", &scope(0))
            .unwrap();
        labels.push((q.to_string(), vec![a.id, b.id]));
        for j in 0..12 {
            s.remember(req(scope(0),format!("Investigation {i}-{j}: {q}. Unrelated alternative under review for another subsystem, not the selected procedure."))).unwrap();
        }
        s.remember(req(scope(1), format!("{q} {decision} {procedure}")))
            .unwrap();
    }
    let emb = LocalHashEmbedder::default();
    reindex_all(&s, &emb).unwrap();
    let mut results = Vec::new();
    for (q, relevant) in labels {
        for mode in ["lexical", "hash", "hybrid", "hybrid_links"] {
            for repeat in 0..5 {
                let mut query = SearchQuery::new(&q, scope(0));
                query.limit = 5;
                let t = Instant::now();
                let ids: Vec<MemoryId> = match mode {
                    "lexical" => search_memories(&s, &query)
                        .unwrap()
                        .hits
                        .into_iter()
                        .map(|h| h.memory.id)
                        .collect(),
                    "hash" => semantic_search_scoped(&s, &emb, &scope(0), &q, 5)
                        .unwrap()
                        .into_iter()
                        .map(|(id, _)| id)
                        .collect(),
                    _ => search_memories_hybrid(
                        &s,
                        &query,
                        &emb,
                        &HybridSearchOptions {
                            expand_links: mode == "hybrid_links",
                            ..Default::default()
                        },
                    )
                    .unwrap()
                    .hits
                    .into_iter()
                    .map(|h| h.memory.id)
                    .collect(),
                };
                let latency = ms(t);
                let found = ids.iter().filter(|id| relevant.contains(id)).count();
                let rr = ids
                    .iter()
                    .position(|id| relevant.contains(id))
                    .map_or(0.0, |p| 1.0 / (p + 1) as f64);
                let bytes: usize = ids
                    .iter()
                    .map(|id| s.get_memory(id).unwrap().content.len())
                    .sum();
                results.push(json!({"query":q,"mode":mode,"repeat":repeat,"relevant_ids":relevant,"returned_ids":ids,"recall_at_5":found as f64/2.0,"precision_at_5":found as f64/5.0,"reciprocal_rank":rr,"latency_ms":latency,"content_only_estimated_tokens":bytes.div_ceil(4)}));
            }
        }
    }
    json!({"queries":6,"relevant_per_query":2,"distractors_per_query":12,"unauthorized_per_query":1,"results":results})
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let value = match args[1].as_str() {
        "scale" => scale(args[2].parse().unwrap(), args[3].parse().unwrap()),
        "worker" => worker(
            Path::new(&args[2]),
            &args[3],
            args[4].parse().unwrap(),
            args[5].parse().unwrap(),
            Path::new(&args[6]),
        ),
        "init" => {
            let mut s = BrainStore::open(Path::new(&args[2])).unwrap();
            s.remember(req(scope(0), "sqlite wal initial transaction".into()))
                .unwrap();
            json!({"ok":true})
        }
        "check" => {
            let s = BrainStore::open(Path::new(&args[2])).unwrap();
            json!({"doctor":s.doctor().unwrap(),"status":s.status_summary(None).unwrap()})
        }
        "lifecycle" => lifecycle(),
        "quality" => quality(),
        _ => panic!("unknown evaluation mode"),
    };
    println!("{}", serde_json::to_string(&value).unwrap());
}
