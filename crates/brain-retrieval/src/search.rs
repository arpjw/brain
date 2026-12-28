use std::fmt::Write as _;

use brain_core::{BrainError, Memory, MemoryKind, MemoryScope, MemoryStatus, Result};
use brain_store::{BrainStore, CURRENT_MEMORY_SQL, store::row_to_memory};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Parameters for a hard-scoped memory search.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchQuery {
    pub query: String,
    pub authorized_scope: MemoryScope,
    #[serde(default)]
    pub kinds: Vec<MemoryKind>,
    #[serde(default)]
    pub statuses: Vec<MemoryStatus>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub include_historical: bool,
    #[serde(default)]
    pub since: Option<DateTime<Utc>>,
    #[serde(default)]
    pub until: Option<DateTime<Utc>>,
    #[serde(default = "default_limit")]
    pub limit: usize,
    #[serde(default)]
    pub offset: usize,
}

fn default_limit() -> usize {
    20
}

impl SearchQuery {
    pub fn new(query: impl Into<String>, authorized_scope: MemoryScope) -> Self {
        Self {
            query: query.into(),
            authorized_scope,
            kinds: Vec::new(),
            statuses: Vec::new(),
            tags: Vec::new(),
            include_historical: false,
            since: None,
            until: None,
            limit: default_limit(),
            offset: 0,
        }
    }
}

/// Ranked memory hit with transparent component scores.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub memory: Memory,
    pub score: f64,
    pub lexical_score: f64,
    pub recency_score: f64,
    pub importance_score: f64,
    pub evidence_score: f64,
    pub scope_score: f64,
}

/// Paginated search output.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResponse {
    pub hits: Vec<SearchHit>,
    pub total_returned: usize,
    pub authorized_scopes: Vec<String>,
}

/// Safely convert arbitrary user input into an FTS5 MATCH expression.
///
/// Strips FTS5 syntax/operators and double-quotes each alphanumeric token, joining
/// with `OR` so natural-language questions ("Why did we choose SQLite?") match
/// relevant memories without throwing FTS5 syntax errors or enabling injection.
pub fn sanitize_fts5_query(raw: &str) -> Option<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut current = String::new();

    for ch in raw.chars() {
        if ch.is_alphanumeric() || ch == '_' {
            current.push(ch.to_ascii_lowercase());
        } else if !current.is_empty() {
            if current.len() >= 2 && !is_stopword(&current) {
                tokens.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        }
    }
    if !current.is_empty() && current.len() >= 2 && !is_stopword(&current) {
        tokens.push(current);
    }

    if tokens.is_empty() {
        // Fallback: keep even short alphanumeric tokens if everything was filtered.
        let fallback: Vec<String> = raw
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|t| !t.is_empty())
            .map(str::to_ascii_lowercase)
            .take(12)
            .collect();
        if fallback.is_empty() {
            return None;
        }
        tokens = fallback;
    }

    tokens.truncate(16);
    let quoted: Vec<String> = tokens
        .into_iter()
        .map(|t| format!("\"{}\"", t.replace('"', "")))
        .collect();
    Some(quoted.join(" OR "))
}

fn is_stopword(w: &str) -> bool {
    matches!(
        w,
        "the"
            | "and"
            | "for"
            | "that"
            | "this"
            | "with"
            | "from"
            | "are"
            | "was"
            | "were"
            | "did"
            | "does"
            | "how"
            | "why"
            | "what"
            | "when"
            | "where"
            | "who"
            | "can"
            | "could"
            | "should"
            | "would"
            | "have"
            | "has"
            | "had"
            | "not"
            | "but"
            | "you"
            | "your"
            | "our"
            | "we"
    )
}

const MEMORY_SELECT: &str = "m.id, m.schema_version, m.kind, m.scope_json, m.title, m.content, m.content_hash, m.status, m.provenance_json, m.evidence_json, m.tags_json, m.importance, m.confidence_json, m.redaction_count, m.suspicious_flags_json, m.created_at, m.updated_at, m.valid_from, m.valid_until, m.revision, m.supersedes, m.superseded_by";

/// Execute a hard-scoped lexical search with multi-signal deterministic ranking.
pub fn search_memories(store: &BrainStore, query: &SearchQuery) -> Result<SearchResponse> {
    let limit = query.limit.clamp(1, 100);
    let authorized_scopes = query.authorized_scope.authorized_read_keys();
    let fts_expr = sanitize_fts5_query(&query.query);

    let candidates: Vec<(Memory, f64)> = if !query.include_historical && fts_expr.is_some() {
        query_fts5(
            store,
            query,
            &authorized_scopes,
            fts_expr.as_deref().unwrap(),
        )?
    } else {
        query_filtered_scan(store, query, &authorized_scopes)?
    };

    let now = Utc::now();
    let target_scope_key = query.authorized_scope.canonical_key();
    let query_tokens = extract_tokens(&query.query);

    let mut hits: Vec<SearchHit> = candidates
        .into_iter()
        .filter(|(m, _)| matches_post_filters(m, query))
        .filter_map(|(mem, raw_lex)| {
            // Double-check hard scope boundary in Rust in addition to SQL WHERE clause.
            if !query.authorized_scope.can_read(&mem.scope) {
                return None;
            }
            let lexical_score = if raw_lex > 0.0 {
                raw_lex
            } else if query_tokens.is_empty() {
                0.5
            } else {
                token_overlap_score(&mem, &query_tokens)
            };
            if !query_tokens.is_empty() && lexical_score <= 0.0 {
                return None;
            }

            let age_days = (now - mem.updated_at).num_seconds().max(0) as f64 / 86_400.0;
            let recency_score = (-age_days / 30.0).exp();
            let importance_score = mem.importance.weight();
            let evidence_bonus = if mem.evidence.is_empty() { 0.0 } else { 0.15 };
            let evidence_score =
                (mem.provenance.source_kind.evidence_weight() + evidence_bonus).min(1.0);
            let scope_score = if mem.scope.canonical_key() == target_scope_key {
                1.0
            } else {
                f64::from(mem.scope.kind().specificity()) / 6.0
            };

            let combined_score = 0.50 * lexical_score
                + 0.15 * importance_score
                + 0.15 * evidence_score
                + 0.10 * scope_score
                + 0.10 * recency_score;

            Some(SearchHit {
                memory: mem,
                score: combined_score,
                lexical_score,
                recency_score,
                importance_score,
                evidence_score,
                scope_score,
            })
        })
        .collect();

    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.memory.updated_at.cmp(&a.memory.updated_at))
    });

    let paginated: Vec<SearchHit> = hits.into_iter().skip(query.offset).take(limit).collect();
    let total_returned = paginated.len();

    Ok(SearchResponse {
        hits: paginated,
        total_returned,
        authorized_scopes,
    })
}

fn query_fts5(
    store: &BrainStore,
    query: &SearchQuery,
    authorized_scopes: &[String],
    fts_expr: &str,
) -> Result<Vec<(Memory, f64)>> {
    let ph = std::iter::repeat_n("?", authorized_scopes.len())
        .collect::<Vec<_>>()
        .join(", ");
    let fetch_cap = (query.limit.clamp(1, 100) + query.offset)
        .saturating_mul(4)
        .max(40);

    let (filters, filter_vals) = filter_sql(query);
    let sql = format!(
        "SELECT {MEMORY_SELECT}, bm25(memories_fts, 2.0, 1.0, 1.5) AS rank_val
         FROM memories_fts
         JOIN memories m ON m.id = memories_fts.memory_id
         WHERE memories_fts MATCH ?
           AND m.scope_key IN ({ph})
           {filters}
         ORDER BY rank_val ASC
         LIMIT ?"
    );

    let mut bind_vals: Vec<rusqlite::types::Value> =
        Vec::with_capacity(authorized_scopes.len() + 2);
    bind_vals.push(rusqlite::types::Value::Text(fts_expr.to_string()));
    for k in authorized_scopes {
        bind_vals.push(rusqlite::types::Value::Text(k.clone()));
    }
    bind_vals.extend(filter_vals);
    bind_vals.push(rusqlite::types::Value::Integer(fetch_cap as i64));

    let mut stmt = store
        .connection()
        .prepare(&sql)
        .map_err(|e| BrainError::Storage(format!("FTS5 prepare failed: {e}")))?;

    let rows = stmt
        .query_map(rusqlite::params_from_iter(bind_vals), |row| {
            let mem = row_to_memory(row)?;
            let bm25: f64 = row.get(22)?;
            Ok((mem, bm25))
        })
        .map_err(|e| BrainError::Storage(format!("FTS5 query failed: {e}")))?;

    let mut out = Vec::new();
    for row in rows {
        let (mem_res, bm25) = row.map_err(|e| BrainError::Storage(e.to_string()))?;
        let mem = mem_res?;
        // SQLite FTS5 bm25() returns negative values where more negative = better match.
        let mag = (-bm25).max(0.0);
        let norm_lex = mag / (1.0 + mag);
        out.push((mem, norm_lex.max(0.1)));
    }
    Ok(out)
}

fn query_filtered_scan(
    store: &BrainStore,
    query: &SearchQuery,
    authorized_scopes: &[String],
) -> Result<Vec<(Memory, f64)>> {
    let ph = std::iter::repeat_n("?", authorized_scopes.len())
        .collect::<Vec<_>>()
        .join(", ");
    let (filters, filter_vals) = filter_sql(query);
    let sql = format!(
        "SELECT {MEMORY_SELECT}
         FROM memories m
         WHERE m.scope_key IN ({ph}) {filters}
         ORDER BY m.updated_at DESC
         LIMIT 500"
    );

    let bind_vals: Vec<rusqlite::types::Value> = authorized_scopes
        .iter()
        .cloned()
        .map(rusqlite::types::Value::Text)
        .chain(filter_vals)
        .collect();

    let mut stmt = store
        .connection()
        .prepare(&sql)
        .map_err(|e| BrainError::Storage(e.to_string()))?;

    let rows = stmt
        .query_map(rusqlite::params_from_iter(bind_vals), row_to_memory)
        .map_err(|e| BrainError::Storage(e.to_string()))?;

    let mut out = Vec::new();
    for row in rows {
        out.push((row.map_err(|e| BrainError::Storage(e.to_string()))??, 0.0));
    }
    Ok(out)
}

/// Build the filters shared by both candidate queries.
///
/// They must run in SQL, before `LIMIT`: filtering a capped candidate set afterwards silently
/// loses matches that rank below unrelated memories.
fn filter_sql(query: &SearchQuery) -> (String, Vec<rusqlite::types::Value>) {
    use rusqlite::types::Value;

    fn any_of(sql: &mut String, vals: &mut Vec<Value>, column: &str, items: Vec<&'static str>) {
        if !items.is_empty() {
            let marks = vec!["?"; items.len()].join(", ");
            let _ = write!(sql, " AND m.{column} IN ({marks})");
            vals.extend(items.into_iter().map(|i| Value::Text(i.to_string())));
        }
    }

    let mut sql = String::new();
    let mut vals = Vec::new();
    if !query.include_historical {
        let _ = write!(sql, " AND {CURRENT_MEMORY_SQL}");
    }
    let kinds = query.kinds.iter().map(|k| k.as_str()).collect();
    any_of(&mut sql, &mut vals, "kind", kinds);
    let statuses = query.statuses.iter().map(|s| s.as_str()).collect();
    any_of(&mut sql, &mut vals, "status", statuses);
    for tag in &query.tags {
        sql.push_str(
            " AND EXISTS (SELECT 1 FROM json_each(m.tags_json) WHERE value = ? COLLATE NOCASE)",
        );
        vals.push(Value::Text(tag.clone()));
    }
    if let Some(since) = query.since {
        sql.push_str(" AND m.updated_at >= ?");
        vals.push(Value::Text(since.to_rfc3339()));
    }
    if let Some(until) = query.until {
        sql.push_str(" AND m.updated_at <= ?");
        vals.push(Value::Text(until.to_rfc3339()));
    }
    (sql, vals)
}

pub(crate) fn matches_post_filters(mem: &Memory, query: &SearchQuery) -> bool {
    if !query.kinds.is_empty() && !query.kinds.contains(&mem.kind) {
        return false;
    }
    if !query.statuses.is_empty() && !query.statuses.contains(&mem.status) {
        return false;
    }
    if !query.include_historical && !mem.is_current_at(Utc::now()) {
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
    if let Some(since) = query.since
        && mem.updated_at < since
    {
        return false;
    }
    if let Some(until) = query.until
        && mem.updated_at > until
    {
        return false;
    }
    true
}

fn extract_tokens(raw: &str) -> Vec<String> {
    raw.split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|t| t.len() >= 2 && !is_stopword(&t.to_ascii_lowercase()))
        .map(str::to_ascii_lowercase)
        .collect()
}

fn token_overlap_score(mem: &Memory, query_tokens: &[String]) -> f64 {
    if query_tokens.is_empty() {
        return 0.5;
    }
    let hay = format!(
        "{} {} {}",
        mem.title.as_deref().unwrap_or(""),
        mem.content,
        mem.tags.join(" ")
    )
    .to_ascii_lowercase();
    let matched = query_tokens
        .iter()
        .filter(|t| hay.contains(t.as_str()))
        .count();
    matched as f64 / query_tokens.len() as f64
}
