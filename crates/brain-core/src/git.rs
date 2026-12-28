use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{BrainError, Result};
use crate::id::RepositoryId;
use crate::memory::{EvidenceKind, EvidenceRef};
use crate::scope::MemoryScope;

/// Read-only, Git-aware project identity detected from a working directory.
///
/// Never mutates the user's Git repository or introduces tracked files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectIdentity {
    pub repository_id: RepositoryId,
    pub is_git: bool,
    pub root_path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_dir: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub common_git_dir: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub detached_head: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_commit: Option<String>,
    pub is_linked_worktree: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sanitized_remote: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_commit: Option<String>,
}

/// Modification time and size of a Git config file.
pub type ConfigStamp = (std::time::SystemTime, u64);

impl ProjectIdentity {
    /// Detect project identity from `dir` (falling back cleanly for non-Git directories).
    pub fn detect(dir: &Path) -> Self {
        let canonical_dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());

        let Some(root_str) = run_git(&canonical_dir, &["rev-parse", "--show-toplevel"]) else {
            return Self::non_git(&canonical_dir);
        };
        let root_path = std::fs::canonicalize(Path::new(&root_str))
            .unwrap_or_else(|_| PathBuf::from(&root_str));

        let git_dir = run_git(&root_path, &["rev-parse", "--git-dir"])
            .map(|p| resolve_relative(&root_path, Path::new(&p)));
        let common_git_dir = run_git(&root_path, &["rev-parse", "--git-common-dir"])
            .map(|p| resolve_relative(&root_path, Path::new(&p)));

        let is_linked_worktree = match (&git_dir, &common_git_dir) {
            (Some(g), Some(c)) => g != c,
            _ => false,
        };
        let worktree_id = if is_linked_worktree {
            git_dir
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().to_string())
        } else {
            None
        };

        let symbolic_branch = run_git(&root_path, &["symbolic-ref", "--short", "-q", "HEAD"]);
        let head_commit = run_git(&root_path, &["rev-parse", "--verify", "-q", "HEAD"]);
        let detached_head = symbolic_branch.is_none() && head_commit.is_some();

        let sanitized_remote = run_git(&root_path, &["config", "--get", "remote.origin.url"])
            .map(|u| sanitize_remote_url(&u));

        let root_commit = run_git(&root_path, &["rev-list", "--max-parents=0", "HEAD"])
            .and_then(|out| out.lines().next().map(ToString::to_string));

        let repository_id = derive_repo_id(
            root_commit.as_deref(),
            sanitized_remote.as_deref(),
            common_git_dir.as_deref(),
            &root_path,
        );

        Self {
            repository_id,
            is_git: true,
            root_path,
            git_dir,
            common_git_dir,
            branch: symbolic_branch,
            detached_head,
            head_commit,
            is_linked_worktree,
            worktree_id,
            sanitized_remote,
            root_commit,
        }
    }

    /// Re-detect only if the checkout moved since this identity was taken.
    ///
    /// Costs one Git process when nothing changed, against several for a full detection.
    /// `config_stamp` holds the state of the Git config (which names the remote) between calls.
    pub fn refreshed(&self, dir: &Path, config_stamp: &mut Option<ConfigStamp>) -> Option<Self> {
        let stamp = self.common_git_dir.as_ref().and_then(|common| {
            let meta = std::fs::metadata(common.join("config")).ok()?;
            Some((meta.modified().ok()?, meta.len()))
        });
        let config_unchanged = stamp.is_some() && *config_stamp == stamp;
        *config_stamp = stamp;
        if config_unchanged
            && let Some(commit) = &self.head_commit
            && let Some(out) = run_git(dir, &["rev-parse", "HEAD", "--abbrev-ref", "HEAD"])
            && out == format!("{commit}\n{}", self.branch.as_deref().unwrap_or("HEAD"))
        {
            return None;
        }
        let current = Self::detect(dir);
        (current != *self).then_some(current)
    }

    fn non_git(canonical_dir: &Path) -> Self {
        let repository_id = directory_repo_id(canonical_dir);
        Self {
            repository_id,
            is_git: false,
            root_path: canonical_dir.to_path_buf(),
            git_dir: None,
            common_git_dir: None,
            branch: None,
            detached_head: false,
            head_commit: None,
            is_linked_worktree: false,
            worktree_id: None,
            sanitized_remote: None,
            root_commit: None,
        }
    }

    /// Identifiers this same checkout would have had at an earlier, less complete stage:
    /// before `git init`, before its first commit, or before it had an `origin` remote.
    pub fn earlier_ids(&self) -> Vec<RepositoryId> {
        if !self.is_git {
            return Vec::new();
        }
        let common = self.common_git_dir.as_deref();
        let root = self.root_commit.as_deref();
        let remote = self.sanitized_remote.as_deref();
        let mut ids = vec![
            directory_repo_id(&self.root_path),
            derive_repo_id(None, None, common, &self.root_path),
            derive_repo_id(None, remote, common, &self.root_path),
            derive_repo_id(root, None, common, &self.root_path),
        ];
        ids.sort();
        ids.dedup();
        ids.retain(|id| *id != self.repository_id);
        ids
    }

    /// Whether `other` was recorded from this same checkout on disk.
    pub fn same_checkout(&self, other: &Self) -> bool {
        if other.is_git {
            self.common_git_dir.is_some() && self.common_git_dir == other.common_git_dir
        } else {
            self.root_path == other.root_path
        }
    }

    /// Build repository-relative file evidence for `raw`, resolved against `base`.
    ///
    /// The file must exist inside the repository, so typos do not become permanently stale.
    pub fn file_evidence(&self, base: &Path, raw: &str) -> Result<EvidenceRef> {
        let joined = base.join(raw);
        let resolved = joined
            .parent()
            .and_then(|p| std::fs::canonicalize(p).ok())
            .zip(joined.file_name())
            .map(|(parent, name)| parent.join(name))
            .filter(|p| p.is_file())
            .ok_or_else(|| {
                BrainError::Validation(format!("evidence file '{raw}' does not exist"))
            })?;
        let relative = resolved.strip_prefix(&self.root_path).map_err(|_| {
            BrainError::Validation(format!(
                "evidence file '{raw}' is outside the current repository"
            ))
        })?;
        let target = relative
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        Ok(EvidenceRef {
            kind: EvidenceKind::FilePath,
            target,
            summary: None,
            fingerprint: None,
        })
    }

    /// Default repository-level scope for this detected project.
    pub fn repository_scope(&self) -> MemoryScope {
        MemoryScope::Repository {
            workspace_id: None,
            repository_id: self.repository_id.clone(),
        }
    }

    /// Most specific active scope (Branch if on a named branch, Worktree if linked, else Repository).
    pub fn active_scope(&self) -> MemoryScope {
        if let Some(branch) = &self.branch {
            MemoryScope::Branch {
                workspace_id: None,
                repository_id: self.repository_id.clone(),
                branch: branch.clone(),
            }
        } else if let Some(wt) = &self.worktree_id {
            MemoryScope::Worktree {
                workspace_id: None,
                repository_id: self.repository_id.clone(),
                worktree_id: wt.clone(),
            }
        } else {
            self.repository_scope()
        }
    }
}

fn directory_repo_id(dir: &Path) -> RepositoryId {
    let hash = short_sha256(&format!("dir:{}", dir.display()));
    RepositoryId::parse(format!("repo_{hash}")).expect("hex hash is valid id")
}

fn derive_repo_id(
    root_commit: Option<&str>,
    sanitized_remote: Option<&str>,
    common_git_dir: Option<&Path>,
    root_path: &Path,
) -> RepositoryId {
    let material = match (root_commit, sanitized_remote) {
        (Some(commit), Some(remote)) => format!("git:root:{commit}:remote:{remote}"),
        (Some(commit), None) => format!("git:root:{commit}"),
        (None, Some(remote)) => format!("git:remote:{remote}"),
        (None, None) => {
            let base = common_git_dir.unwrap_or(root_path);
            format!("git:path:{}", base.display())
        }
    };
    let hash = short_sha256(&material);
    RepositoryId::parse(format!("repo_{hash}")).expect("hex hash is valid id")
}

/// Strip credentials/userinfo from remote URLs before fingerprinting or persisting.
pub fn sanitize_remote_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches(".git");
    if let Some(scheme_idx) = trimmed.find("://") {
        let after_scheme = &trimmed[scheme_idx + 3..];
        let without_creds = after_scheme
            .split_once('@')
            .map_or(after_scheme, |(_, rest)| rest);
        return without_creds.to_ascii_lowercase();
    }
    if let Some((_, rest)) = trimmed.split_once('@') {
        return rest.replace(':', "/").to_ascii_lowercase();
    }
    trimmed.to_ascii_lowercase()
}

fn resolve_relative(base: &Path, p: &Path) -> PathBuf {
    let joined = if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    };
    std::fs::canonicalize(&joined).unwrap_or(joined)
}

fn run_git(dir: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn short_sha256(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    let mut out = String::with_capacity(24);
    for b in &digest[..12] {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}
