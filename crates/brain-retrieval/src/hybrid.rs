//! Stage 2 hybrid lexical+embedding retrieval (RRF), Stage 3 ranking signals
//! (active-file boost, access-frequency decay, link traversal), and consolidation analysis.

use std::collections::{HashMap, HashSet};

use brain_core::{Memory, MemoryId, MemoryScope, Result};
use brain_embeddings::{
    Embedder, cosine_similarity, memory_embedding_text, reciprocal_rank_fusion,
    semantic_search_scoped,
};
use brain_store::BrainStore;
use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::search::{SearchHit, SearchQuery, SearchResponse, search_memories};

/// Options for Stage 2/3 hybrid & graph-aware search.
#[derive(Debug, Clone, Default)]
pub struct HybridSearchOptions {
    /// Active or git-modified repository-relative file paths for Stage 3 relevance boosting.
    pub relevant_files: Vec<String>,
    /// Expand top hits by 1-hop `memory_links` (multi-hop decision chains).
    pub expand_links: bool,
    /// Record retrieval access counts in SQLite for frequency/recency signals.
    pub record_access: bool,
    /// RRF constant `k` (default 60.0).
    pub rrf_k: Option<f64>,
}

/// Perform Stage 2 hybrid lexical + local-embedding retrieval with Stage 3 ranking signals.
///
/// Hard scope authorization is enforced in SQL for both FTS5 and embedding lookups, and
/// re-verified in Rust before returning any hit.
pub fn search_memories_hybrid(
    store: &BrainStore,
    query: &SearchQuery,
    embedder: &dyn Embedder,
    opts: &HybridSearchOptions,
) -> Result<SearchResponse> {
    let mut expanded_query = query.clone();
    expanded_query.limit = (query.limit.saturating_add(query.offset)).clamp(1, 100) * 2;
    expanded_query.offset = 0;

    let lexical = search_memories(store, &expanded_query)?;
    let semantic = if query.query.trim().is_empty() {
        Vec::new()
    } else {
        semantic_search_scoped(
            store,
            embedder,
            &query.authorized_scope,
            &query.query,
            expanded_query.limit,
        )?
    };

    let lexical_ranks: Vec<(MemoryId, usize)> = lexical
        .hits
        .iter()
        .enumerate()
        .map(|(i, h)| (h.memory.id.clone(), i))
        .collect();
    let semantic_ranks: Vec<(MemoryId, usize)> = semantic
        .iter()
        .enumerate()
        .map(|(i, (id, _))| (id.clone(), i))
        .collect();

    let rrf_k = opts.rrf_k.unwrap_or(60.0);
    let rrf_scores = reciprocal_rank_fusion(&lexical_ranks, &semantic_ranks, rrf_k);

    let mut by_id: HashMap<MemoryId, SearchHit> = lexical
        .hits
        .into_iter()
        .map(|h| (h.memory.id.clone(), h))
        .collect();

    let sem_map: HashMap<MemoryId, f32> = semantic.into_iter().collect();

    for (id, sim) in &sem_map {
        if by_id.contains_key(id) {
            continue;
        }
        let Ok(mem) = store.get_memory_scoped(id, &query.authorized_scope) else {
            continue;
        };
        if !matches_filters(&mem, query) {
            continue;
        }
        by_id.insert(
            id.clone(),
            SearchHit {
                memory: mem,
                score: f64::from(*sim),
                lexical_score: 0.0,
                recency_score: 0.5,
                importance_score: 0.5,
                evidence_score: 0.25,
                scope_score: 0.5,
            },
        );
    }

    // Optional Stage 3: deterministic 1-hop linked decision expansion for top hits.
    if opts.expand_links {
        const MAX_LINK_NEIGHBORS: usize = 20;
        let mut sorted_seeds: Vec<(&MemoryId, f64)> =
            by_id.iter().map(|(id, h)| (id, h.score)).collect();
        sorted_seeds.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then_with(|| a.0.as_str().cmp(b.0.as_str()))
        });
        let seed_ids: Vec<MemoryId> = sorted_seeds
            .into_iter()
            .take(5)
            .map(|(id, _)| id.clone())
            .collect();
        let mut visited: HashSet<MemoryId> = by_id.keys().cloned().collect();
        let mut added = 0usize;
        for seed in seed_ids {
            if added >= MAX_LINK_NEIGHBORS {
                break;
            }
            if let Ok(links) = store.list_links(&seed) {
                for link in links {
                    if added >= MAX_LINK_NEIGHBORS {
                        break;
                    }
                    let neighbor = if link.from_id == seed {
                        link.to_id
                    } else {
                        link.from_id
                    };
                    if !visited.insert(neighbor.clone()) {
                        continue;
                    }
                    if let Ok(mem) = store.get_memory_scoped(&neighbor, &query.authorized_scope) {
                        if matches_filters(&mem, query) {
                            by_id.insert(
                                neighbor,
                                SearchHit {
                                    memory: mem,
                                    score: 0.35,
                                    lexical_score: 0.0,
                                    recency_score: 0.5,
                                    importance_score: 0.6,
                                    evidence_score: 0.5,
                                    scope_score: 0.6,
                                },
                            );
                            added += 1;
                        }
                    }
                }
            }
        }
    }

    let all_ids: Vec<MemoryId> = by_id.keys().cloned().collect();
    let access_stats = store.get_access_stats(&all_ids).unwrap_or_default();
    let now = Utc::now();

    let mut hits: Vec<SearchHit> = by_id
        .into_values()
        .filter(|h| query.authorized_scope.can_read(&h.memory.scope))
        .map(|mut h| {
            let rrf = rrf_scores.get(&h.memory.id).copied().unwrap_or(0.0);
            let sem = f64::from(sem_map.get(&h.memory.id).copied().unwrap_or(0.0));
            let file_boost = compute_file_boost(&h.memory, &opts.relevant_files);
            let access_boost = access_stats.get(&h.memory.id).map_or(0.0, |(cnt, last)| {
                let freq = ((*cnt as f64) + 1.0).ln() / 5.0;
                let decay = last.map_or(0.5, |ts| {
                    let days = (now - ts).num_hours().max(0) as f64 / 24.0;
                    1.0 / (1.0 + days / 30.0)
                });
                (freq * decay).min(0.15)
            });

            // Blend normalized RRF + semantic similarity + lexical base + Stage 3 signals.
            let rrf_norm = (rrf * (rrf_k + 1.0) / 2.0).min(1.0);
            h.score = 0.45 * h.score + 0.30 * rrf_norm + 0.15 * sem + file_boost + access_boost;
            h
        })
        .collect();

    hits.sort_by(|a, b| b.score.total_cmp(&a.score));

    let limit = query.limit.clamp(1, 100);
    let paginated: Vec<SearchHit> = hits.into_iter().skip(query.offset).take(limit).collect();

    if opts.record_access && !paginated.is_empty() {
        let returned_ids: Vec<MemoryId> = paginated.iter().map(|h| h.memory.id.clone()).collect();
        let _ = store.record_access(&returned_ids);
    }

    Ok(SearchResponse {
        total_returned: paginated.len(),
        hits: paginated,
        authorized_scopes: query.authorized_scope.authorized_read_keys(),
    })
}

fn matches_filters(mem: &Memory, query: &SearchQuery) -> bool {
    if !query.include_historical && !mem.status.is_current() {
        return false;
    }
    if !query.kinds.is_empty() && !query.kinds.contains(&mem.kind) {
        return false;
    }
    if !query.statuses.is_empty() && !query.statuses.contains(&mem.status) {
        return false;
    }
    if !query.tags.is_empty()
        && !query
            .tags
            .iter()
            .all(|t| mem.tags.iter().any(|mt| mt.eq_ignore_ascii_case(t)))
    {
        return false;
    }
    if let Some(since) = query.since {
        if mem.updated_at < since {
            return false;
        }
    }
    if let Some(until) = query.until {
        if mem.updated_at > until {
            return false;
        }
    }
    true
}

fn compute_file_boost(mem: &Memory, relevant_files: &[String]) -> f64 {
    if relevant_files.is_empty() {
        return 0.0;
    }
    let matches = relevant_files.iter().any(|rf| {
        let rf_norm = rf.trim();
        if rf_norm.is_empty() {
            return false;
        }
        mem.evidence
            .iter()
            .any(|e| e.target.contains(rf_norm) || rf_norm.contains(&e.target))
            || mem.content.contains(rf_norm)
    });
    if matches { 0.15 } else { 0.0 }
}

/// Pair of semantically near-duplicate memories surfaced for review/consolidation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NearDuplicatePair {
    pub memory_a: MemoryId,
    pub memory_b: MemoryId,
    pub similarity: f32,
}

/// Candidate contradiction pair surfaced without silent overwrite.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContradictionCandidate {
    pub memory_a: MemoryId,
    pub memory_b: MemoryId,
    pub reason: String,
}

/// Deterministic offline consolidation report for an authorized scope.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsolidationReport {
    pub memories_scanned: usize,
    pub near_duplicates: Vec<NearDuplicatePair>,
    pub contradiction_candidates: Vec<ContradictionCandidate>,
}

/// Scan current memories in `authorized_scope` for semantic near-duplicates and
/// potential contradictions without mutating or overwriting any records.
pub fn analyze_consolidation(
    store: &BrainStore,
    authorized_scope: &MemoryScope,
    embedder: &dyn Embedder,
    duplicate_threshold: f32,
) -> Result<ConsolidationReport> {
    let memories = store.list_memories(authorized_scope, false, 500, 0)?;
    let vectors: Vec<Vec<f32>> = memories
        .iter()
        .map(|m| embedder.embed(&memory_embedding_text(m)))
        .collect();

    let mut near_duplicates = Vec::new();
    let mut contradiction_candidates = Vec::new();
    let mut seen_contra: HashSet<(String, String)> = HashSet::new();

    for i in 0..memories.len() {
        for j in (i + 1)..memories.len() {
            if memories[i].kind != memories[j].kind {
                continue;
            }
            let sim = cosine_similarity(&vectors[i], &vectors[j]);
            if sim >= duplicate_threshold {
                near_duplicates.push(NearDuplicatePair {
                    memory_a: memories[i].id.clone(),
                    memory_b: memories[j].id.clone(),
                    similarity: sim,
                });
            }
        }
        for other_id in store.detect_contradiction_candidates(&memories[i])? {
            let a = memories[i].id.as_str().to_string();
            let b = other_id.as_str().to_string();
            let pair = if a < b { (a, b) } else { (b, a) };
            if seen_contra.insert(pair) {
                contradiction_candidates.push(ContradictionCandidate {
                    memory_a: memories[i].id.clone(),
                    memory_b: other_id,
                    reason: "shared title or overlapping subject with negation shift".into(),
                });
            }
        }
    }

    Ok(ConsolidationReport {
        memories_scanned: memories.len(),
        near_duplicates,
        contradiction_candidates,
    })
}
