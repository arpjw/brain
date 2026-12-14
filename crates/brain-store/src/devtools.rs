//! High-leverage developer-tool workflows built on `brain`'s scoped SQLite + L0/L1/L2 engine:
//!
//! 1. Git staleness detection & non-destructive Git hook installation (`check_git_staleness`, `install_git_hooks`).
//! 2. `brain blame <file>` institutional memory join over memories, L2 events, and `git log` (`blame_file`).
//! 3. Merge-friendly `.brain/team.jsonl` team memory sync (`team_push`, `team_pull`, `team_status`).
//! 4. Closed-loop "replay & verify" consolidation (`replay_consolidation`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use brain_core::{
    BrainError, EvidenceKind, Memory, MemoryId, MemoryKind, MemoryScope, MemoryStatus, Result,
    ReviseMemoryRequest, validate_scope,
};
use serde::{Deserialize, Serialize};

use crate::{BrainStore, EventSearchHit, ExportFormat, export_memories, import_memories};

/// One memory flagged as potentially stale because referenced files or commits moved.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaleMemoryItem {
    pub memory_id: MemoryId,
    pub title: Option<String>,
    pub kind: MemoryKind,
    pub reason: String,
    pub changed_files: Vec<String>,
    pub marked_disputed: bool,
}

/// Summary of a Git staleness scan.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StalenessReport {
    pub memories_checked: usize,
    pub stale_count: usize,
    pub marked_disputed: usize,
    pub cache_entries_invalidated: usize,
    pub items: Vec<StaleMemoryItem>,
}

/// One `git log` commit entry joined with `brain` memories.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlameCommit {
    pub commit: String,
    pub date: String,
    pub author: String,
    pub subject: String,
    pub linked_memory_ids: Vec<MemoryId>,
}

/// Institutional memory report for a single repository-relative file (`brain blame`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileBlameReport {
    pub file: String,
    pub decisions: Vec<Memory>,
    pub negative_knowledge: Vec<Memory>,
    pub other_memories: Vec<Memory>,
    pub event_hits: Vec<EventSearchHit>,
    pub recent_commits: Vec<BlameCommit>,
}

/// Result of syncing `.brain/team.jsonl`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamSyncReport {
    pub file_path: PathBuf,
    pub exported_or_imported: usize,
    pub skipped: usize,
    pub local_shareable_count: usize,
    pub file_record_count: usize,
}

/// Result of closed-loop "replay & verify" consolidation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplayReport {
    pub queries_replayed: usize,
    pub baseline_hits: usize,
    pub candidate_hits: usize,
    pub zero_hop_cache_promotions: usize,
    pub episodes_indexed: usize,
    pub stale_expired: u64,
    pub promoted: bool,
    pub applied: bool,
    pub rationale: String,
}

impl BrainStore {
    /// Detect current memories whose referenced evidence files changed or were deleted in Git.
    pub fn check_git_staleness(
        &mut self,
        authorized_scope: &MemoryScope,
        repo_root: &Path,
        mark_disputed: bool,
    ) -> Result<StalenessReport> {
        validate_scope(authorized_scope)?;
        let memories = self.list_memories(authorized_scope, false, 1000, 0)?;
        let mut items = Vec::new();
        let mut marked_count = 0usize;
        let mut changed_file_set: BTreeSet<String> = BTreeSet::new();

        for mem in &memories {
            let mut ev_files: Vec<String> = mem
                .evidence
                .iter()
                .filter(|e| matches!(e.kind, EvidenceKind::FilePath))
                .map(|e| e.target.clone())
                .collect();
            ev_files.sort();
            ev_files.dedup();
            if ev_files.is_empty() {
                continue;
            }

            let mut changed_for_mem = Vec::new();
            let mut deleted_for_mem = Vec::new();

            for rel in &ev_files {
                let abs = repo_root.join(rel);
                if !abs.exists() {
                    deleted_for_mem.push(rel.clone());
                    changed_file_set.insert(rel.clone());
                }
            }

            if let Some(commit) = mem.provenance.commit.as_deref() {
                if let Some(diff_files) = git_diff_files_since(repo_root, commit) {
                    for rel in &ev_files {
                        if diff_files.contains(rel) && !deleted_for_mem.contains(rel) {
                            changed_for_mem.push(rel.clone());
                            changed_file_set.insert(rel.clone());
                        }
                    }
                }
            }

            let mut all_changed = deleted_for_mem.clone();
            all_changed.extend(changed_for_mem.clone());
            if all_changed.is_empty() {
                continue;
            }

            let reason = if deleted_for_mem.is_empty() {
                format!(
                    "referenced file(s) modified since commit {}: {}",
                    mem.provenance.commit.as_deref().unwrap_or("unknown"),
                    changed_for_mem.join(", ")
                )
            } else {
                format!("referenced file(s) deleted: {}", deleted_for_mem.join(", "))
            };

            let mut did_mark = false;
            if mark_disputed && mem.status != MemoryStatus::Disputed {
                let _ = self.revise_memory(ReviseMemoryRequest {
                    memory_id: mem.id.clone(),
                    expected_revision: Some(mem.revision),
                    title: None,
                    content: None,
                    status: Some(MemoryStatus::Disputed),
                    tags: None,
                    importance: None,
                    reason: Some(format!("git staleness check: {reason}")),
                })?;
                did_mark = true;
                marked_count += 1;
            }

            items.push(StaleMemoryItem {
                memory_id: mem.id.clone(),
                title: mem.title.clone(),
                kind: mem.kind,
                reason,
                changed_files: all_changed,
                marked_disputed: did_mark,
            });
        }

        // Invalidate any L0 hot_cache entry whose key or value mentions a changed file.
        let mut cache_invalidated = 0usize;
        if mark_disputed && !changed_file_set.is_empty() {
            let entries = self.hot_cache_list(authorized_scope, false, 200)?;
            for entry in entries {
                let touches = changed_file_set
                    .iter()
                    .any(|f| entry.key.contains(f) || entry.value.contains(f));
                if touches && self.hot_cache_invalidate(authorized_scope, &entry.key, None)? {
                    cache_invalidated += 1;
                }
            }
        }

        Ok(StalenessReport {
            memories_checked: memories.len(),
            stale_count: items.len(),
            marked_disputed: marked_count,
            cache_entries_invalidated: cache_invalidated,
            items,
        })
    }

    /// Join `brain` decisions, negative knowledge, L2 event-log hits, and `git log` commits
    /// for a repository-relative file (`brain blame`).
    pub fn blame_file(
        &self,
        authorized_scope: &MemoryScope,
        repo_root: &Path,
        rel_path: &str,
    ) -> Result<FileBlameReport> {
        validate_scope(authorized_scope)?;
        let normalized = normalize_rel_path(rel_path)?;
        let filename = Path::new(&normalized)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&normalized);

        let memories = self.list_memories(authorized_scope, false, 1000, 0)?;
        let mut decisions = Vec::new();
        let mut negative_knowledge = Vec::new();
        let mut other_memories = Vec::new();
        let mut commit_to_mem: BTreeMap<String, Vec<MemoryId>> = BTreeMap::new();

        for mem in memories {
            let ev_match = mem.evidence.iter().any(|e| {
                matches!(e.kind, EvidenceKind::FilePath)
                    && (e.target == normalized || e.target.ends_with(&normalized))
            });
            let text_match = mem.content.contains(&normalized)
                || mem
                    .title
                    .as_deref()
                    .is_some_and(|t| t.contains(&normalized))
                || (filename.len() >= 5 && mem.content.contains(filename));

            if ev_match || text_match {
                if let Some(c) = &mem.provenance.commit {
                    commit_to_mem
                        .entry(c.clone())
                        .or_default()
                        .push(mem.id.clone());
                }
                match mem.kind {
                    MemoryKind::Decision => decisions.push(mem),
                    MemoryKind::Negative => negative_knowledge.push(mem),
                    _ => other_memories.push(mem),
                }
            }
        }

        let event_hits = self
            .search_events(authorized_scope, &normalized, 15)
            .unwrap_or_default();

        let recent_commits = git_log_for_file(repo_root, &normalized)
            .into_iter()
            .map(|(commit, date, author, subject)| {
                let mut linked = Vec::new();
                for (prefix, ids) in &commit_to_mem {
                    if commit.starts_with(prefix) || prefix.starts_with(&commit) {
                        linked.extend(ids.iter().cloned());
                    }
                }
                BlameCommit {
                    commit,
                    date,
                    author,
                    subject,
                    linked_memory_ids: linked,
                }
            })
            .collect();

        Ok(FileBlameReport {
            file: normalized,
            decisions,
            negative_knowledge,
            other_memories,
            event_hits,
            recent_commits,
        })
    }

    /// Export shareable repository memories (decisions, negative knowledge, procedures, facts)
    /// into deterministic, merge-friendly `.brain/team.jsonl`.
    pub fn team_push(&self, repo_scope: &MemoryScope, repo_root: &Path) -> Result<TeamSyncReport> {
        validate_scope(repo_scope)?;
        let team_file = team_file_path(repo_root);
        let memories = self.list_memories(repo_scope, false, 2000, 0)?;
        let mut shareable: Vec<Memory> = memories
            .into_iter()
            .filter(|m| is_team_shareable(m, repo_scope))
            .collect();

        // Deterministic ordering by (scope_key, content_hash, id) for minimal git diffs.
        shareable.sort_by(|a, b| {
            a.scope
                .canonical_key()
                .cmp(&b.scope.canonical_key())
                .then_with(|| a.content_hash.cmp(&b.content_hash))
                .then_with(|| a.id.as_str().cmp(b.id.as_str()))
        });

        if let Some(parent) = team_file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut out = String::new();
        for m in &shareable {
            let line =
                serde_json::to_string(m).map_err(|e| BrainError::Serialization(e.to_string()))?;
            out.push_str(&line);
            out.push('\n');
        }
        std::fs::write(&team_file, out)?;

        Ok(TeamSyncReport {
            file_path: team_file,
            exported_or_imported: shareable.len(),
            skipped: 0,
            local_shareable_count: shareable.len(),
            file_record_count: shareable.len(),
        })
    }

    /// Idempotently import `.brain/team.jsonl` into the local store with strict scope validation.
    pub fn team_pull(
        &mut self,
        repo_scope: &MemoryScope,
        repo_root: &Path,
    ) -> Result<TeamSyncReport> {
        validate_scope(repo_scope)?;
        let team_file = team_file_path(repo_root);
        if !team_file.exists() {
            return Ok(TeamSyncReport {
                file_path: team_file,
                exported_or_imported: 0,
                skipped: 0,
                local_shareable_count: self.count_team_shareable(repo_scope)?,
                file_record_count: 0,
            });
        }
        let raw = std::fs::read_to_string(&team_file)?;
        let file_lines = raw.lines().filter(|l| !l.trim().is_empty()).count();
        let rep = import_memories(self, &raw, ExportFormat::Jsonl, repo_scope)?;
        Ok(TeamSyncReport {
            file_path: team_file,
            exported_or_imported: rep.imported,
            skipped: rep.deduplicated,
            local_shareable_count: self.count_team_shareable(repo_scope)?,
            file_record_count: file_lines,
        })
    }

    /// Compare local shareable memory count against `.brain/team.jsonl`.
    pub fn team_status(
        &self,
        repo_scope: &MemoryScope,
        repo_root: &Path,
    ) -> Result<TeamSyncReport> {
        validate_scope(repo_scope)?;
        let team_file = team_file_path(repo_root);
        let file_lines = if team_file.exists() {
            std::fs::read_to_string(&team_file)?
                .lines()
                .filter(|l| !l.trim().is_empty())
                .count()
        } else {
            0
        };
        Ok(TeamSyncReport {
            file_path: team_file,
            exported_or_imported: 0,
            skipped: 0,
            local_shareable_count: self.count_team_shareable(repo_scope)?,
            file_record_count: file_lines,
        })
    }

    fn count_team_shareable(&self, repo_scope: &MemoryScope) -> Result<usize> {
        Ok(self
            .list_memories(repo_scope, false, 2000, 0)?
            .into_iter()
            .filter(|m| is_team_shareable(m, repo_scope))
            .count())
    }

    /// Closed-loop "replay & verify" consolidation:
    ///
    /// Forks authorized-scope memories into an isolated in-memory candidate store, runs retention
    /// sweep + L0 hot-cache promotion + L1 episode indexing, replays deterministic probe queries
    /// against both baseline and candidate, and only promotes if recall is preserved and net
    /// epistemic value improves.
    pub fn replay_consolidation(
        &mut self,
        authorized_scope: &MemoryScope,
        working_ttl_hours: u64,
        apply: bool,
    ) -> Result<ReplayReport> {
        validate_scope(authorized_scope)?;

        // Build deterministic probe queries from current memories + L2 events.
        let baseline_memories = self.list_memories(authorized_scope, false, 200, 0)?;
        let mut probe_queries: Vec<String> = Vec::new();
        for m in baseline_memories.iter().take(15) {
            if let Some(title) = &m.title {
                if title.trim().len() >= 3 {
                    probe_queries.push(title.clone());
                }
            }
        }
        let desc = self.describe_events(authorized_scope)?;
        for sample in desc.sample_events.iter().take(5) {
            probe_queries.push(sample.kind.clone());
        }
        probe_queries.sort();
        probe_queries.dedup();

        // Fork authorized memories into an isolated in-memory candidate store.
        let exported = export_memories(self, authorized_scope, false, ExportFormat::Jsonl)?;
        let mut candidate = BrainStore::open_in_memory()?;
        if !exported.trim().is_empty() {
            let _ = import_memories(
                &mut candidate,
                &exported,
                ExportFormat::Jsonl,
                authorized_scope,
            )?;
        }

        // Run candidate consolidation actions on the fork.
        let sweep = candidate.sweep_expired(working_ttl_hours)?;

        // Candidate L0 promotions: critical/high-importance decisions not yet in L0 hot_cache.
        let existing_cache: BTreeSet<String> = self
            .hot_cache_list(authorized_scope, false, 200)?
            .into_iter()
            .map(|e| e.key)
            .collect();
        let mut cache_candidates: Vec<(String, String)> = Vec::new();
        for m in &baseline_memories {
            if matches!(m.kind, MemoryKind::Decision | MemoryKind::Negative) {
                if let Some(title) = &m.title {
                    let key = format!(
                        "decision.{}",
                        title
                            .to_ascii_lowercase()
                            .chars()
                            .map(|c| if c.is_alphanumeric() { c } else { '_' })
                            .collect::<String>()
                    );
                    if !existing_cache.contains(&key) && cache_candidates.len() < 5 {
                        cache_candidates.push((key, m.content.chars().take(240).collect()));
                    }
                }
            }
        }
        for (k, v) in &cache_candidates {
            let _ = candidate.hot_cache_set(authorized_scope, k, v, Vec::new());
        }

        // Candidate L1 session episodes for sessions without summaries.
        let sessions = self.list_sessions(authorized_scope, None, None, 50)?;
        let unsummarized_sessions: Vec<(String, String)> = sessions
            .into_iter()
            .filter(|s| s.episode_summary.is_none())
            .take(10)
            .map(|s| {
                let summary = format!(
                    "Session {} ({} events, seq {}..={})",
                    s.session_id, s.event_count, s.first_seq, s.last_seq
                );
                (s.session_id, summary)
            })
            .collect();

        // Replay probe queries against baseline vs candidate.
        let mut baseline_hits = 0usize;
        let mut candidate_hits = 0usize;
        for q in &probe_queries {
            if !self
                .list_memories(authorized_scope, false, 200, 0)?
                .iter()
                .filter(|m| {
                    m.content
                        .to_ascii_lowercase()
                        .contains(&q.to_ascii_lowercase())
                        || m.title.as_deref().is_some_and(|t| {
                            t.to_ascii_lowercase().contains(&q.to_ascii_lowercase())
                        })
                })
                .collect::<Vec<_>>()
                .is_empty()
            {
                baseline_hits += 1;
            }
            let cand_mem_hit = candidate
                .list_memories(authorized_scope, false, 200, 0)?
                .iter()
                .any(|m| {
                    m.content
                        .to_ascii_lowercase()
                        .contains(&q.to_ascii_lowercase())
                        || m.title.as_deref().is_some_and(|t| {
                            t.to_ascii_lowercase().contains(&q.to_ascii_lowercase())
                        })
                });
            let cand_cache_hit = candidate
                .hot_cache_list(authorized_scope, false, 200)?
                .iter()
                .any(|c| {
                    c.value
                        .to_ascii_lowercase()
                        .contains(&q.to_ascii_lowercase())
                });
            if cand_mem_hit || cand_cache_hit {
                candidate_hits += 1;
            }
        }

        let recall_ok = candidate_hits >= baseline_hits;
        let has_improvement = sweep.total_expired > 0
            || !cache_candidates.is_empty()
            || !unsummarized_sessions.is_empty();
        let promoted = recall_ok && has_improvement;

        let mut applied = false;
        if promoted && apply {
            let _ = self.sweep_expired(working_ttl_hours)?;
            for (k, v) in &cache_candidates {
                let _ = self.hot_cache_set(authorized_scope, k, v, Vec::new());
            }
            for (sid, sum) in &unsummarized_sessions {
                let _ = self.upsert_session_episode(authorized_scope, sid, sum);
            }
            applied = true;
        }

        let rationale = if !recall_ok {
            "Rejected candidate: replay recall dropped below baseline".to_string()
        } else if !has_improvement {
            "No-op: store is already consolidated (no expired items, new L0 cache entries, or unsummarized sessions)".to_string()
        } else if applied {
            "Promoted and applied candidate consolidation after verifying zero recall loss"
                .to_string()
        } else {
            "Candidate verified with zero recall loss (re-run with --apply to promote)".to_string()
        };

        Ok(ReplayReport {
            queries_replayed: probe_queries.len(),
            baseline_hits,
            candidate_hits,
            zero_hop_cache_promotions: cache_candidates.len(),
            episodes_indexed: unsummarized_sessions.len(),
            stale_expired: sweep.total_expired,
            promoted,
            applied,
            rationale,
        })
    }
}

/// Install non-destructive, idempotent `post-commit` and `post-checkout` Git hooks
/// that keep staleness and `.brain/team.jsonl` in sync automatically.
pub fn install_git_hooks(repo_root: &Path, brain_bin: &str) -> Result<Vec<PathBuf>> {
    let hooks_dir = repo_root.join(".git").join("hooks");
    if !hooks_dir.exists() {
        return Err(BrainError::Validation(format!(
            "no .git/hooks directory found at {}",
            repo_root.display()
        )));
    }
    let marker = "# brain-managed-hook";
    let mut installed = Vec::new();

    for (hook_name, snippet) in [
        (
            "post-commit",
            format!(
                "\n{marker}\nif command -v {brain_bin} >/dev/null 2>&1; then\n  {brain_bin} stale --mark-disputed --quiet >/dev/null 2>&1 || true\nfi\n"
            ),
        ),
        (
            "post-checkout",
            format!(
                "\n{marker}\nif command -v {brain_bin} >/dev/null 2>&1; then\n  {brain_bin} team pull --quiet >/dev/null 2>&1 || true\n  {brain_bin} stale --mark-disputed --quiet >/dev/null 2>&1 || true\nfi\n"
            ),
        ),
    ] {
        let path = hooks_dir.join(hook_name);
        let existing = if path.exists() {
            std::fs::read_to_string(&path)?
        } else {
            "#!/bin/sh\n".to_string()
        };
        if !existing.contains(marker) {
            let mut next = existing;
            next.push_str(&snippet);
            std::fs::write(&path, next)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
            }
        }
        installed.push(path);
    }
    Ok(installed)
}

fn team_file_path(repo_root: &Path) -> PathBuf {
    repo_root.join(".brain").join("team.jsonl")
}

fn is_team_shareable(m: &Memory, repo_scope: &MemoryScope) -> bool {
    matches!(
        m.kind,
        MemoryKind::Decision | MemoryKind::Negative | MemoryKind::Procedural | MemoryKind::Semantic
    ) && matches!(m.status, MemoryStatus::Verified | MemoryStatus::Active)
        && repo_scope.can_read(&m.scope)
        && !matches!(m.scope, MemoryScope::Global | MemoryScope::Session { .. })
}

fn normalize_rel_path(raw: &str) -> Result<String> {
    let trimmed = raw.trim().replace('\\', "/");
    let stripped = trimmed.strip_prefix("./").unwrap_or(&trimmed);
    if stripped.is_empty()
        || stripped.starts_with('/')
        || stripped.split('/').any(|seg| seg == "..")
    {
        return Err(BrainError::Validation(format!(
            "file path must be repository-relative without '..' traversal: '{raw}'"
        )));
    }
    Ok(stripped.to_string())
}

fn git_diff_files_since(repo_root: &Path, commit: &str) -> Option<BTreeSet<String>> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["diff", "--name-only", &format!("{commit}..HEAD")])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    Some(
        stdout
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(ToString::to_string)
            .collect(),
    )
}

fn git_log_for_file(repo_root: &Path, rel_path: &str) -> Vec<(String, String, String, String)> {
    let Ok(out) = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["log", "-n", "10", "--format=%H|%ai|%an|%s", "--", rel_path])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(4, '|');
            Some((
                parts.next()?.to_string(),
                parts.next()?.to_string(),
                parts.next()?.to_string(),
                parts.next()?.to_string(),
            ))
        })
        .collect()
}
