use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::{BrainError, Result};
use crate::id::{RepositoryId, SessionId, TaskId, WorkspaceId};

/// Coarse category of a [`MemoryScope`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeKind {
    Global,
    Workspace,
    Repository,
    Branch,
    Worktree,
    Task,
    Session,
}

impl ScopeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Workspace => "workspace",
            Self::Repository => "repository",
            Self::Branch => "branch",
            Self::Worktree => "worktree",
            Self::Task => "task",
            Self::Session => "session",
        }
    }

    /// Higher specificity means closer to the active execution context.
    pub fn specificity(self) -> u8 {
        match self {
            Self::Global => 1,
            Self::Workspace => 2,
            Self::Repository => 3,
            Self::Branch | Self::Worktree => 4,
            Self::Task => 5,
            Self::Session => 6,
        }
    }
}

impl fmt::Display for ScopeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// First-class hierarchical isolation boundary for memories, checkpoints, and events.
///
/// Hierarchy:
/// `Global -> Workspace -> Repository -> Branch / Worktree -> Task -> Session`
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MemoryScope {
    Global,
    Workspace {
        workspace_id: WorkspaceId,
    },
    Repository {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workspace_id: Option<WorkspaceId>,
        repository_id: RepositoryId,
    },
    Branch {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workspace_id: Option<WorkspaceId>,
        repository_id: RepositoryId,
        branch: String,
    },
    Worktree {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workspace_id: Option<WorkspaceId>,
        repository_id: RepositoryId,
        worktree_id: String,
    },
    Task {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workspace_id: Option<WorkspaceId>,
        repository_id: RepositoryId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
        task_id: TaskId,
    },
    Session {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workspace_id: Option<WorkspaceId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repository_id: Option<RepositoryId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        task_id: Option<TaskId>,
        session_id: SessionId,
    },
}

impl MemoryScope {
    pub fn kind(&self) -> ScopeKind {
        match self {
            Self::Global => ScopeKind::Global,
            Self::Workspace { .. } => ScopeKind::Workspace,
            Self::Repository { .. } => ScopeKind::Repository,
            Self::Branch { .. } => ScopeKind::Branch,
            Self::Worktree { .. } => ScopeKind::Worktree,
            Self::Task { .. } => ScopeKind::Task,
            Self::Session { .. } => ScopeKind::Session,
        }
    }

    pub fn repository_id(&self) -> Option<&RepositoryId> {
        match self {
            Self::Global | Self::Workspace { .. } => None,
            Self::Repository { repository_id, .. }
            | Self::Branch { repository_id, .. }
            | Self::Worktree { repository_id, .. }
            | Self::Task { repository_id, .. } => Some(repository_id),
            Self::Session { repository_id, .. } => repository_id.as_ref(),
        }
    }

    pub fn workspace_id(&self) -> Option<&WorkspaceId> {
        match self {
            Self::Global => None,
            Self::Workspace { workspace_id } => Some(workspace_id),
            Self::Repository { workspace_id, .. }
            | Self::Branch { workspace_id, .. }
            | Self::Worktree { workspace_id, .. }
            | Self::Task { workspace_id, .. }
            | Self::Session { workspace_id, .. } => workspace_id.as_ref(),
        }
    }

    /// Deterministic canonical key used for exact SQL scope matching and deduplication.
    pub fn canonical_key(&self) -> String {
        match self {
            Self::Global => "global".to_string(),
            Self::Workspace { workspace_id } => format!("ws:{workspace_id}"),
            Self::Repository { repository_id, .. } => format!("repo:{repository_id}"),
            Self::Branch {
                repository_id,
                branch,
                ..
            } => format!("repo:{repository_id}:branch:{branch}"),
            Self::Worktree {
                repository_id,
                worktree_id,
                ..
            } => format!("repo:{repository_id}:wt:{worktree_id}"),
            Self::Task {
                repository_id,
                task_id,
                ..
            } => format!("repo:{repository_id}:task:{task_id}"),
            Self::Session { session_id, .. } => format!("ses:{session_id}"),
        }
    }

    /// Returns the exact ordered list of canonical scope keys that a query executed
    /// in `self` is authorized to read.
    ///
    /// Isolation invariants:
    /// - `Global` can ONLY read `Global` (never exposes private repository or branch data).
    /// - `Workspace` can read `Workspace` + `Global`.
    /// - `Repository` can read `Repository` + optional `Workspace` + `Global` (never sibling repos).
    /// - `Branch` / `Worktree` can read itself + parent `Repository` + optional `Workspace` + `Global`
    ///   (never sibling branches or unrelated repos).
    /// - `Task` can read itself + optional `Branch` + `Repository` + optional `Workspace` + `Global`.
    /// - `Session` can read itself + optional `Task` + optional `Branch` + optional `Repository`
    ///   + optional `Workspace` + `Global`.
    pub fn authorized_read_keys(&self) -> Vec<String> {
        let mut keys = Vec::with_capacity(6);
        keys.push(self.canonical_key());

        match self {
            Self::Global => {}
            Self::Workspace { .. } => {
                keys.push("global".to_string());
            }
            Self::Repository { workspace_id, .. } => {
                if let Some(ws) = workspace_id {
                    keys.push(format!("ws:{ws}"));
                }
                keys.push("global".to_string());
            }
            Self::Branch {
                workspace_id,
                repository_id,
                ..
            }
            | Self::Worktree {
                workspace_id,
                repository_id,
                ..
            } => {
                keys.push(format!("repo:{repository_id}"));
                if let Some(ws) = workspace_id {
                    keys.push(format!("ws:{ws}"));
                }
                keys.push("global".to_string());
            }
            Self::Task {
                workspace_id,
                repository_id,
                branch,
                ..
            } => {
                if let Some(b) = branch {
                    keys.push(format!("repo:{repository_id}:branch:{b}"));
                }
                keys.push(format!("repo:{repository_id}"));
                if let Some(ws) = workspace_id {
                    keys.push(format!("ws:{ws}"));
                }
                keys.push("global".to_string());
            }
            Self::Session {
                workspace_id,
                repository_id,
                branch,
                task_id,
                ..
            } => {
                if let (Some(repo), Some(task)) = (repository_id, task_id) {
                    keys.push(format!("repo:{repo}:task:{task}"));
                }
                if let (Some(repo), Some(b)) = (repository_id, branch) {
                    keys.push(format!("repo:{repo}:branch:{b}"));
                }
                if let Some(repo) = repository_id {
                    keys.push(format!("repo:{repo}"));
                }
                if let Some(ws) = workspace_id {
                    keys.push(format!("ws:{ws}"));
                }
                keys.push("global".to_string());
            }
        }

        keys
    }

    /// Returns true if a reader operating in `self` is authorized to see a record in `record_scope`.
    pub fn can_read(&self, record_scope: &MemoryScope) -> bool {
        let target = record_scope.canonical_key();
        self.authorized_read_keys().iter().any(|k| k == &target)
    }

    /// Parse a compact CLI scope specification such as `global`, `repo:<id>`, `branch:<id>:<name>`,
    /// `ws:<id>`, `task:<repo>:<task>`, or `session:<id>`.
    pub fn parse_cli(
        spec: &str,
        default_repo: Option<&RepositoryId>,
        default_branch: Option<&str>,
    ) -> Result<Self> {
        let trimmed = spec.trim();
        if trimmed.eq_ignore_ascii_case("global") {
            return Ok(Self::Global);
        }
        if trimmed.eq_ignore_ascii_case("repo") || trimmed.eq_ignore_ascii_case("repository") {
            let repo = default_repo.ok_or_else(|| {
                BrainError::Validation(
                    "repository scope requested but no repository detected".into(),
                )
            })?;
            return Ok(Self::Repository {
                workspace_id: None,
                repository_id: repo.clone(),
            });
        }
        if trimmed.eq_ignore_ascii_case("branch") {
            let repo = default_repo.ok_or_else(|| {
                BrainError::Validation("branch scope requested but no repository detected".into())
            })?;
            let branch = default_branch.ok_or_else(|| {
                BrainError::Validation("branch scope requested but no Git branch detected".into())
            })?;
            return Ok(Self::Branch {
                workspace_id: None,
                repository_id: repo.clone(),
                branch: branch.to_string(),
            });
        }
        if let Some(rest) = trimmed.strip_prefix("ws:") {
            return Ok(Self::Workspace {
                workspace_id: WorkspaceId::parse(rest)?,
            });
        }
        if let Some(rest) = trimmed.strip_prefix("repo:") {
            if let Some((repo_part, branch_part)) = rest.split_once(":branch:") {
                return Ok(Self::Branch {
                    workspace_id: None,
                    repository_id: RepositoryId::parse(repo_part)?,
                    branch: branch_part.to_string(),
                });
            }
            if let Some((repo_part, task_part)) = rest.split_once(":task:") {
                return Ok(Self::Task {
                    workspace_id: None,
                    repository_id: RepositoryId::parse(repo_part)?,
                    branch: None,
                    task_id: TaskId::parse(task_part)?,
                });
            }
            return Ok(Self::Repository {
                workspace_id: None,
                repository_id: RepositoryId::parse(rest)?,
            });
        }
        if let Some(rest) = trimmed.strip_prefix("branch:") {
            let repo = default_repo.ok_or_else(|| {
                BrainError::Validation("branch:<name> requires a detected repository".into())
            })?;
            return Ok(Self::Branch {
                workspace_id: None,
                repository_id: repo.clone(),
                branch: rest.to_string(),
            });
        }
        if let Some(rest) = trimmed.strip_prefix("task:") {
            let repo = default_repo.ok_or_else(|| {
                BrainError::Validation("task:<id> requires a detected repository".into())
            })?;
            return Ok(Self::Task {
                workspace_id: None,
                repository_id: repo.clone(),
                branch: default_branch.map(ToString::to_string),
                task_id: TaskId::parse(rest)?,
            });
        }
        if let Some(rest) = trimmed.strip_prefix("session:") {
            return Ok(Self::Session {
                workspace_id: None,
                repository_id: default_repo.cloned(),
                branch: default_branch.map(ToString::to_string),
                task_id: None,
                session_id: SessionId::parse(rest)?,
            });
        }

        Err(BrainError::Validation(format!(
            "unrecognized scope specification '{spec}'; expected global, repo, branch, ws:<id>, repo:<id>, branch:<name>, task:<id>, or session:<id>"
        )))
    }
}

impl fmt::Display for MemoryScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.canonical_key())
    }
}
