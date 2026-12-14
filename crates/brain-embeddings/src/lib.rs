//! Optional local-first offline embeddings for `brain`.
//!
//! Provides a pluggable [`Embedder`] trait and [`LocalHashEmbedder`], a deterministic,
//! zero-network, zero-model feature-hashed word + subword (char 3-gram) + bigram embedder
//! suitable for offline hybrid lexical+semantic retrieval and near-duplicate detection.

use std::collections::HashMap;

use brain_core::{Memory, MemoryId, MemoryScope, Result};
use brain_store::BrainStore;
use sha2::{Digest, Sha256};

/// Pluggable local embedding provider.
pub trait Embedder: Send + Sync {
    /// Stable model identifier stored alongside vectors in SQLite.
    /// Must encode algorithm version and dimensionality to prevent incompatible vector reuse.
    fn model_id(&self) -> &str;

    /// Output vector dimensionality.
    fn dimensions(&self) -> usize;

    /// Compute an L2-normalized embedding vector for `text`.
    fn embed(&self, text: &str) -> Vec<f32>;
}

/// Deterministic offline feature-hashed word + bigram + char-trigram embedder.
///
/// Note: this provides deterministic lexical/subword similarity without external model
/// weights, GPU, or network access; it is not a learned neural semantic embedding model.
#[derive(Debug, Clone)]
pub struct LocalHashEmbedder {
    dims: usize,
    model_id: String,
}

impl Default for LocalHashEmbedder {
    fn default() -> Self {
        Self::new(256)
    }
}

impl LocalHashEmbedder {
    pub fn new(dims: usize) -> Self {
        let dims = dims.clamp(32, 2048);
        Self {
            dims,
            model_id: format!("local-hash-v1-d{dims}"),
        }
    }

    fn add_feature(vec: &mut [f32], feature: &str, weight: f32) {
        let mut hasher = Sha256::new();
        hasher.update(feature.as_bytes());
        let digest = hasher.finalize();
        let idx =
            u32::from_le_bytes([digest[0], digest[1], digest[2], digest[3]]) as usize % vec.len();
        let sign = if (digest[4] & 1) == 0 { 1.0 } else { -1.0 };
        vec[idx] += sign * weight;
    }
}

impl Embedder for LocalHashEmbedder {
    fn model_id(&self) -> &str {
        &self.model_id
    }

    fn dimensions(&self) -> usize {
        self.dims
    }

    fn embed(&self, text: &str) -> Vec<f32> {
        let mut vec = vec![0.0f32; self.dims];
        let tokens: Vec<String> = text
            .split(|c: char| !c.is_alphanumeric())
            .map(str::to_ascii_lowercase)
            .filter(|t| t.len() >= 2)
            .collect();

        for tok in &tokens {
            Self::add_feature(&mut vec, &format!("w:{tok}"), 1.5);
            let chars: Vec<char> = tok.chars().collect();
            if chars.len() >= 3 {
                for win in chars.windows(3) {
                    let tri: String = win.iter().collect();
                    Self::add_feature(&mut vec, &format!("c:{tri}"), 0.5);
                }
            }
        }

        for pair in tokens.windows(2) {
            Self::add_feature(&mut vec, &format!("b:{}_{}", pair[0], pair[1]), 1.0);
        }

        let norm = vec.iter().map(|v| v * v).sum::<f32>().sqrt();
        if norm > 0.0 {
            for v in &mut vec {
                *v /= norm;
            }
        }
        vec
    }
}

/// Cosine similarity between two equal-length vectors (returns `0.0` if mismatched or zero).
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for (&x, &y) in a.iter().zip(b.iter()) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom > 0.0 {
        (dot / denom).clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

/// Combine lexical and semantic rank lists using Reciprocal Rank Fusion (RRF).
pub fn reciprocal_rank_fusion(
    lexical_ranks: &[(MemoryId, usize)],
    semantic_ranks: &[(MemoryId, usize)],
    k: f64,
) -> HashMap<MemoryId, f64> {
    let mut scores: HashMap<MemoryId, f64> = HashMap::new();
    for (id, rank) in lexical_ranks {
        *scores.entry(id.clone()).or_insert(0.0) += 1.0 / (k + (*rank as f64) + 1.0);
    }
    for (id, rank) in semantic_ranks {
        *scores.entry(id.clone()).or_insert(0.0) += 1.0 / (k + (*rank as f64) + 1.0);
    }
    scores
}

/// Format a memory's searchable text for embedding.
pub fn memory_embedding_text(memory: &Memory) -> String {
    let mut s = String::new();
    if let Some(title) = &memory.title {
        s.push_str(title);
        s.push('\n');
    }
    s.push_str(&memory.content);
    if !memory.tags.is_empty() {
        s.push('\n');
        s.push_str(&memory.tags.join(" "));
    }
    s
}

/// Compute and persist the embedding for a single memory.
pub fn index_memory(store: &BrainStore, embedder: &dyn Embedder, memory: &Memory) -> Result<()> {
    let vec = embedder.embed(&memory_embedding_text(memory));
    store.upsert_embedding(&memory.id, embedder.model_id(), &vec)
}

/// Reindex embeddings for all current memories in the store.
pub fn reindex_all(store: &BrainStore, embedder: &dyn Embedder) -> Result<u64> {
    let mut stmt = store
        .connection()
        .prepare(
            "SELECT id FROM memories WHERE status IN ('proposed','active','verified','disputed')",
        )
        .map_err(|e| brain_core::BrainError::Storage(e.to_string()))?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|e| brain_core::BrainError::Storage(e.to_string()))?;
    let mut ids = Vec::new();
    for row in rows {
        ids.push(MemoryId::parse(
            row.map_err(|e| brain_core::BrainError::Storage(e.to_string()))?,
        )?);
    }
    drop(stmt);

    let mut count = 0u64;
    for id in ids {
        let mem = store.get_memory(&id)?;
        index_memory(store, embedder, &mem)?;
        count += 1;
    }
    Ok(count)
}

/// Perform scoped vector similarity search over stored embeddings.
pub fn semantic_search_scoped(
    store: &BrainStore,
    embedder: &dyn Embedder,
    authorized_scope: &MemoryScope,
    query_text: &str,
    limit: usize,
) -> Result<Vec<(MemoryId, f32)>> {
    let q_vec = embedder.embed(query_text);
    let stored = store.list_embeddings_scoped(authorized_scope, embedder.model_id())?;
    let mut ranked: Vec<(MemoryId, f32)> = stored
        .into_iter()
        .map(|(id, v)| (id, cosine_similarity(&q_vec, &v)))
        .filter(|(_, sim)| *sim > 0.05)
        .collect();
    ranked.sort_by(|a, b| {
        b.1.total_cmp(&a.1)
            .then_with(|| a.0.as_str().cmp(b.0.as_str()))
    });
    ranked.truncate(limit);
    Ok(ranked)
}

/// Find semantically near-duplicate current memories in the same authorized scope.
pub fn find_near_duplicates(
    store: &BrainStore,
    embedder: &dyn Embedder,
    candidate: &Memory,
    threshold: f32,
) -> Result<Vec<(MemoryId, f32)>> {
    let c_vec = embedder.embed(&memory_embedding_text(candidate));
    let stored = store.list_embeddings_scoped(&candidate.scope, embedder.model_id())?;
    let mut dupes: Vec<(MemoryId, f32)> = stored
        .into_iter()
        .filter(|(id, _)| id != &candidate.id)
        .map(|(id, v)| (id, cosine_similarity(&c_vec, &v)))
        .filter(|(_, sim)| *sim >= threshold)
        .collect();
    dupes.sort_by(|a, b| {
        b.1.total_cmp(&a.1)
            .then_with(|| a.0.as_str().cmp(b.0.as_str()))
    });
    Ok(dupes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_hash_embedder_ranks_similar_texts_higher() {
        let emb = LocalHashEmbedder::default();
        let a = emb.embed("Use bundled SQLite WAL mode with FTS5 for local storage");
        let b = emb.embed("SQLite WAL mode and FTS5 local persistence backend");
        let c = emb.embed("Configure Kubernetes ingress TLS certificates in production");
        assert!(cosine_similarity(&a, &b) > cosine_similarity(&a, &c));
        assert!(cosine_similarity(&a, &b) > 0.35);
    }
}
