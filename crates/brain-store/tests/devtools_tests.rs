use std::process::Command;

use brain_core::{
    AgentIdentity, CreateMemoryRequest, EvidenceKind, EvidenceRef, Importance, MemoryKind,
    MemoryScope, MemoryStatus, Provenance, RepositoryId, SourceKind,
};
use brain_store::{BrainStore, install_git_hooks};
use chrono::Utc;
use tempfile::TempDir;

fn git(dir: &std::path::Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn init_git_repo() -> (TempDir, String) {
    let tmp = TempDir::new().unwrap();
    git(tmp.path(), &["init"]);
    git(tmp.path(), &["config", "user.email", "test@example.com"]);
    git(tmp.path(), &["config", "user.name", "Test"]);
    std::fs::create_dir_all(tmp.path().join("src")).unwrap();
    std::fs::write(tmp.path().join("src/auth.rs"), "pub fn login() {}\n").unwrap();
    git(tmp.path(), &["add", "."]);
    git(tmp.path(), &["commit", "-m", "initial auth module"]);
    let head = git(tmp.path(), &["rev-parse", "HEAD"]);
    (tmp, head)
}

#[test]
fn git_staleness_blame_hooks_team_sync_and_replay_all_work_end_to_end() {
    let (repo_dir, commit1) = init_git_repo();
    let repo_id = RepositoryId::parse("repo_devtools").unwrap();
    let scope = MemoryScope::Repository {
        workspace_id: None,
        repository_id: repo_id.clone(),
    };

    let mut store = BrainStore::open_in_memory().unwrap();
    let mem = store
        .remember(CreateMemoryRequest {
            kind: MemoryKind::Decision,
            scope: scope.clone(),
            title: Some("Auth token strategy".into()),
            content: "src/auth.rs uses short-lived JWTs with rotating refresh tokens.".into(),
            status: None,
            provenance: Provenance {
                source_kind: SourceKind::UserDeclared,
                agent: Some(AgentIdentity::new("codex")),
                session_id: None,
                event_id: None,
                repository_id: Some(repo_id.clone()),
                commit: Some(commit1),
                recorded_at: Utc::now(),
            },
            evidence: vec![EvidenceRef {
                kind: EvidenceKind::FilePath,
                target: "src/auth.rs".into(),
                summary: Some("login entrypoint".into()),
                fingerprint: None,
            }],
            tags: vec!["auth".into()],
            importance: Importance::High,
            confidence: None,
            valid_from: None,
            valid_until: None,
            supersedes: None,
        })
        .unwrap()
        .memory;

    // 1. Before file changes, staleness check reports 0 stale.
    let s0 = store
        .check_git_staleness(&scope, repo_dir.path(), false)
        .unwrap();
    assert_eq!(s0.stale_count, 0);

    // 2. brain blame joins decision + git commit for src/auth.rs.
    let blame = store
        .blame_file(&scope, repo_dir.path(), "src/auth.rs")
        .unwrap();
    assert_eq!(blame.decisions.len(), 1);
    assert_eq!(blame.recent_commits.len(), 1);
    assert!(blame.recent_commits[0].linked_memory_ids.contains(&mem.id));

    // 3. Team sync push -> fresh store pull preserves decision cleanly.
    let push_rep = store.team_push(&scope, repo_dir.path()).unwrap();
    assert_eq!(push_rep.exported_or_imported, 1);
    assert!(repo_dir.path().join(".brain/team.jsonl").exists());

    let mut teammate = BrainStore::open_in_memory().unwrap();
    let pull_rep = teammate.team_pull(&scope, repo_dir.path()).unwrap();
    assert_eq!(pull_rep.exported_or_imported, 1);
    let pull_again = teammate.team_pull(&scope, repo_dir.path()).unwrap();
    assert_eq!(pull_again.exported_or_imported, 0);
    assert_eq!(pull_again.skipped, 1);

    // 4. Replay & verify consolidation promotes L0 cache with zero recall loss.
    let dry = store.replay_consolidation(&scope, 168, false).unwrap();
    assert!(dry.promoted);
    assert!(!dry.applied);
    assert!(dry.zero_hop_cache_promotions >= 1);

    let applied = store.replay_consolidation(&scope, 168, true).unwrap();
    assert!(applied.promoted);
    assert!(applied.applied);
    assert!(!store.hot_cache_list(&scope, false, 10).unwrap().is_empty());

    // 5. Modify src/auth.rs in a new commit -> staleness marks memory Disputed & invalidates cache!
    std::fs::write(
        repo_dir.path().join("src/auth.rs"),
        "pub fn login() { /* OAuth2 */ }\n",
    )
    .unwrap();
    git(repo_dir.path(), &["add", "."]);
    git(
        repo_dir.path(),
        &["commit", "-m", "refactor auth to OAuth2"],
    );

    let s1 = store
        .check_git_staleness(&scope, repo_dir.path(), true)
        .unwrap();
    assert_eq!(s1.stale_count, 1);
    assert_eq!(s1.marked_disputed, 1);
    assert_eq!(
        store.get_memory(&mem.id).unwrap().status,
        MemoryStatus::Disputed
    );

    // 6. Install Git hooks idempotently without clobbering existing content.
    let hooks = install_git_hooks(repo_dir.path(), "brain").unwrap();
    assert_eq!(hooks.len(), 2);
    let hooks_again = install_git_hooks(repo_dir.path(), "brain").unwrap();
    assert_eq!(hooks_again.len(), 2);
    let pc = std::fs::read_to_string(repo_dir.path().join(".git/hooks/post-commit")).unwrap();
    assert_eq!(pc.matches("# brain-managed-hook").count(), 1);
}
