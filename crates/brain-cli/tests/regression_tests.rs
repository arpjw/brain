//! End-to-end regressions for the pre-release audit, driven through the real `brain` binary.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Output, Stdio};

use brain_store::BrainStore;
use serde_json::{Value, json};
use tempfile::TempDir;

struct Env {
    tmp: TempDir,
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn commit_file(dir: &Path, name: &str, content: &str) {
    std::fs::write(dir.join(name), content).unwrap();
    git(dir, &["add", name]);
    git(dir, &["commit", "-q", "-m", name]);
}

impl Env {
    fn new() -> Self {
        Self {
            tmp: TempDir::new().unwrap(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.tmp.path().join(name)
    }

    fn init_git(dir: &Path) {
        git(dir, &["init", "-q"]);
        git(dir, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        git(dir, &["config", "user.email", "test@example.com"]);
        git(dir, &["config", "user.name", "Test"]);
        git(dir, &["config", "commit.gpgsign", "false"]);
    }

    fn repo(&self, name: &str) -> PathBuf {
        let dir = self.path(name);
        std::fs::create_dir(&dir).unwrap();
        Self::init_git(&dir);
        commit_file(&dir, "seed.txt", name);
        dir
    }

    fn command(&self, cwd: &Path, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_brain"));
        cmd.current_dir(cwd)
            .env("BRAIN_DATA_DIR", self.path("data"))
            .env("BRAIN_CONFIG", self.path("no-config.toml"))
            .args(args);
        cmd
    }

    fn output(&self, cwd: &Path, args: &[&str]) -> Output {
        self.command(cwd, args).output().unwrap()
    }

    fn run(&self, cwd: &Path, args: &[&str]) -> String {
        let out = self.output(cwd, args);
        assert!(
            out.status.success(),
            "brain {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn json(&self, cwd: &Path, args: &[&str]) -> Value {
        let mut all = vec!["--json"];
        all.extend(args);
        serde_json::from_str(&self.run(cwd, &all)).unwrap()
    }

    fn fails(&self, cwd: &Path, args: &[&str]) -> String {
        let out = self.output(cwd, args);
        assert!(!out.status.success(), "brain {args:?} should fail");
        String::from_utf8(out.stderr).unwrap()
    }

    fn remember(&self, cwd: &Path, args: &[&str]) -> String {
        let mut all = vec!["remember"];
        all.extend(args);
        let out = self.json(cwd, &all);
        out["memory"]["id"].as_str().unwrap().to_string()
    }

    fn recall(&self, cwd: &Path, args: &[&str]) -> Vec<Value> {
        let mut all = vec!["recall"];
        all.extend(args);
        self.json(cwd, &all)["hits"].as_array().unwrap().clone()
    }

    fn sql(&self, sql: &str) {
        let store = BrainStore::open(&self.path("data").join("brain.db")).unwrap();
        store.connection().execute_batch(sql).unwrap();
    }
}

struct Mcp {
    child: Child,
    out: BufReader<ChildStdout>,
}

impl Mcp {
    fn start(env: &Env, cwd: &Path) -> Self {
        let mut child = env
            .command(cwd, &["mcp", "--harness", "test"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        Self { child, out }
    }

    fn call(&mut self, name: &str, arguments: &Value) -> Result<Value, String> {
        let request = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        });
        writeln!(self.child.stdin.as_mut().unwrap(), "{request}").unwrap();
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        let response: Value = serde_json::from_str(&line).unwrap();
        let text = response["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string();
        if response["result"]["isError"] == true {
            Err(text)
        } else {
            Ok(serde_json::from_str(&text).unwrap())
        }
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn connect_never_destroys_existing_config() {
    let env = Env::new();
    let dir = env.path("cfg");
    std::fs::create_dir(&dir).unwrap();

    let mcp = dir.join(".mcp.json");
    std::fs::write(&mcp, r#"{"mcpServers":{"other":{"command":"x"}}}"#).unwrap();
    env.run(&dir, &["connect", "claude-code", "--output", ".mcp.json"]);
    let merged = read_json(&mcp);
    assert_eq!(merged["mcpServers"]["other"]["command"], "x");
    assert_eq!(merged["mcpServers"]["brain"]["command"], "brain");
    assert!(merged.get("mcp_json").is_none());

    // Hooks go to the settings file, next to the user's own, without duplicating on re-run.
    let settings = dir.join("settings.json");
    std::fs::write(
        &settings,
        r#"{"model":"m","hooks":{"Stop":[{"hooks":[{"type":"command","command":"mine"}]}]}}"#,
    )
    .unwrap();
    for _ in 0..2 {
        env.run(
            &dir,
            &["connect", "claude-code", "--output", "settings.json"],
        );
    }
    let merged = read_json(&settings);
    assert_eq!(merged["model"], "m");
    assert_eq!(merged["hooks"]["Stop"].as_array().unwrap().len(), 2);
    assert_eq!(merged["hooks"]["SessionStart"].as_array().unwrap().len(), 1);
    env.run(
        &dir,
        &["disconnect", "claude-code", "--target", "settings.json"],
    );
    let cleaned = read_json(&settings);
    assert_eq!(cleaned["hooks"]["Stop"][0]["hooks"][0]["command"], "mine");
    assert!(cleaned["hooks"].get("SessionStart").is_none());

    // Files brain cannot parse are left exactly as they were.
    let jsonc = dir.join("opencode.jsonc");
    let original = "{\n  // my comment\n  \"model\": \"x\"\n}\n";
    std::fs::write(&jsonc, original).unwrap();
    let err = env.fails(&dir, &["connect", "opencode", "--output", "opencode.jsonc"]);
    assert!(err.contains("nothing was changed"), "{err}");
    assert_eq!(std::fs::read_to_string(&jsonc).unwrap(), original);

    let toml = dir.join("config.toml");
    std::fs::write(&toml, "# keep me\nmodel = \"m\"\n").unwrap();
    env.run(&dir, &["connect", "codex", "--output", "config.toml"]);
    let text = std::fs::read_to_string(&toml).unwrap();
    assert!(text.contains("# keep me") && text.contains("[mcp_servers.brain]"));
}

#[test]
fn memories_follow_a_project_through_git_init_first_commit_and_new_remote() {
    let env = Env::new();
    let dir = env.path("proj");
    std::fs::create_dir(&dir).unwrap();
    env.remember(&dir, &["alpha before git init"]);
    Env::init_git(&dir);
    env.remember(&dir, &["bravo before first commit"]);
    commit_file(&dir, "a.txt", "a");
    env.remember(&dir, &["charlie before remote"]);
    env.run(&dir, &["checkpoint", "--objective", "delta checkpoint"]);
    env.run(&dir, &["cache", "set", "k", "echo cache"]);
    git(
        &dir,
        &["remote", "add", "origin", "git@example.com:o/one.git"],
    );

    for word in ["alpha", "bravo", "charlie"] {
        assert_eq!(env.recall(&dir, &[word]).len(), 1, "{word}");
    }
    let context = env.run(&dir, &["context"]);
    assert!(context.contains("delta checkpoint") && context.contains("echo cache"));
    // The moved record still deduplicates, and the indexes stay consistent.
    let again = env.json(&dir, &["remember", "charlie before remote"]);
    assert_eq!(again["deduplicated"], true);
    assert_eq!(env.json(&dir, &["doctor"])["ok"], true);

    // A different remote may be a different project, so it takes an explicit command.
    git(
        &dir,
        &["remote", "set-url", "origin", "git@example.com:o/two.git"],
    );
    assert_eq!(env.recall(&dir, &["charlie"]).len(), 0);
    let out = env.output(&dir, &["init"]);
    let notes = String::from_utf8(out.stderr).unwrap();
    let old = notes
        .split_once("brain adopt ")
        .and_then(|(_, rest)| rest.split('`').next())
        .unwrap();
    env.run(&dir, &["adopt", old]);
    assert_eq!(env.recall(&dir, &["charlie"]).len(), 1);
}

#[test]
fn unknown_config_keys_are_rejected() {
    let env = Env::new();
    let dir = env.repo("proj");
    let config = env.path("config.toml");
    std::fs::write(&config, "[storage]\nbusy_timout_ms = 3\n").unwrap();
    let err = env.fails(&dir, &["--config", config.to_str().unwrap(), "status"]);
    assert!(err.contains("busy_timout_ms"), "{err}");
}

#[test]
fn separate_projects_are_not_merged_by_identity_reconciliation() {
    let env = Env::new();
    let one = env.repo("one");
    env.remember(&one, &["private to one"]);
    // Same root commit, different directory and its own remote.
    let two = env.path("two");
    git(
        env.tmp.path(),
        &["clone", "-q", one.to_str().unwrap(), two.to_str().unwrap()],
    );
    git(
        &two,
        &["remote", "set-url", "origin", "git@example.com:o/two.git"],
    );
    assert_eq!(env.recall(&two, &["private"]).len(), 0);
    assert_eq!(env.recall(&one, &["private"]).len(), 1);
}

#[test]
fn mcp_memories_are_repository_wide_and_the_server_follows_branches() {
    let env = Env::new();
    let dir = env.repo("proj");
    git(&dir, &["checkout", "-q", "-b", "feature"]);
    let mut mcp = Mcp::start(&env, &dir);
    let saved = mcp
        .call(
            "brain_remember",
            &json!({"content": "zeta choice", "kind": "decision"}),
        )
        .unwrap();
    assert_eq!(saved["memory"]["scope"]["kind"], "repository");
    let checkpoint = mcp
        .call("brain_checkpoint", &json!({"objective": "f"}))
        .unwrap();
    assert_eq!(checkpoint["scope"]["branch"], "feature");

    git(&dir, &["checkout", "-q", "main"]);
    let checkpoint = mcp
        .call("brain_checkpoint", &json!({"objective": "m"}))
        .unwrap();
    assert_eq!(checkpoint["scope"]["branch"], "main");
    assert_eq!(env.recall(&dir, &["zeta"]).len(), 1);

    // New commits and remotes are picked up mid-session too.
    commit_file(&dir, "later.txt", "later");
    git(
        &dir,
        &["remote", "add", "origin", "git@example.com:o/p.git"],
    );
    let saved = mcp
        .call("brain_remember", &json!({"content": "kappa"}))
        .unwrap();
    let head = Command::new("git")
        .arg("-C")
        .arg(&dir)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    assert_eq!(
        saved["memory"]["provenance"]["commit"],
        String::from_utf8(head.stdout).unwrap().trim()
    );
    assert_eq!(env.recall(&dir, &["zeta"]).len(), 1);
    assert_eq!(env.recall(&dir, &["kappa"]).len(), 1);

    // Memories stranded on a branch by older versions can be promoted.
    git(&dir, &["checkout", "-q", "feature"]);
    env.remember(&dir, &["--scope", "branch", "stranded fact"]);
    env.remember(
        &dir,
        &["--scope", "branch", "--kind", "working", "stranded scratch"],
    );
    git(&dir, &["checkout", "-q", "main"]);
    assert_eq!(env.recall(&dir, &["stranded"]).len(), 0);
    let dry = env.json(&dir, &["promote", "--branch", "feature", "--dry-run"]);
    assert_eq!(dry["promoted"].as_array().unwrap().len(), 1);
    assert_eq!(env.recall(&dir, &["stranded"]).len(), 0);
    env.run(&dir, &["promote", "--branch", "feature"]);
    assert_eq!(env.recall(&dir, &["stranded"]).len(), 1);
}

#[test]
fn writes_cannot_reach_another_repository() {
    let env = Env::new();
    let (a, b) = (env.repo("a"), env.repo("b"));
    env.remember(&b, &["--kind", "working", "xylophone note"]);
    let fact = env.remember(&b, &["marimba fact"]);
    let other = env.remember(&b, &["other fact"]);
    env.sql("UPDATE memories SET updated_at = '2020-01-01T00:00:00+00:00' WHERE kind = 'working'");

    let mut mcp = Mcp::start(&env, &a);
    let swept = mcp.call("brain_sweep", &json!({})).unwrap();
    assert_eq!(swept["total_expired"], 0);
    let huge = mcp.call("brain_sweep", &json!({"working_ttl_hours": u64::MAX}));
    assert!(huge.is_ok());
    let err = mcp
        .call(
            "brain_remember",
            &json!({"content": "mine", "supersedes": fact}),
        )
        .unwrap_err();
    assert!(err.contains("cannot be superseded"), "{err}");

    env.fails(&a, &["remember", "mine", "--supersedes", &fact]);
    env.fails(&a, &["revise", &fact, "--content", "changed"]);
    env.fails(
        &a,
        &["conflicts", "--record-a", &fact, "--record-b", &other],
    );
    assert_eq!(env.json(&a, &["sweep"])["total_expired"], 0);
    assert_eq!(env.recall(&b, &["xylophone"]).len(), 1);
    assert_eq!(env.recall(&b, &["marimba"]).len(), 1);
    // The owner can still do all of it.
    assert_eq!(env.json(&b, &["sweep"])["total_expired"], 1);
    env.run(&b, &["revise", &fact, "--content", "changed"]);
}

#[test]
fn agents_cannot_mark_memories_verified() {
    let env = Env::new();
    let dir = env.repo("proj");
    let mut mcp = Mcp::start(&env, &dir);
    let saved = mcp
        .call(
            "brain_remember",
            &json!({"content": "user approved it", "source_kind": "user_declared"}),
        )
        .unwrap();
    assert_eq!(saved["memory"]["status"], "active");
    let id = saved["memory"]["id"].as_str().unwrap();
    assert!(
        mcp.call(
            "brain_revise",
            &json!({"memory_id": id, "status": "verified"})
        )
        .is_err()
    );

    env.run(&dir, &["revise", id, "--status", "verified"]);
    let rewrite = json!({"memory_id": id, "content": "something else"});
    assert!(mcp.call("brain_revise", &rewrite).is_err());
    let replaced = mcp
        .call(
            "brain_remember",
            &json!({"content": "something else", "supersedes": id}),
        )
        .unwrap();
    assert_eq!(replaced["memory"]["status"], "proposed");
}

#[test]
fn stale_flags_file_evidence_until_the_memory_is_confirmed() {
    let env = Env::new();
    let dir = env.repo("proj");
    std::fs::create_dir(dir.join("src")).unwrap();
    commit_file(&dir, "src/a.rs", "1");
    // CLI paths are relative to the working directory; MCP paths to the repository.
    let id = env.remember(&dir.join("src"), &["a.rs holds one", "--file", "a.rs"]);
    let mut mcp = Mcp::start(&env, &dir);
    mcp.call(
        "brain_remember",
        &json!({"content": "also a", "files": ["src/a.rs"]}),
    )
    .unwrap();
    assert!(
        mcp.call(
            "brain_remember",
            &json!({"content": "x", "files": ["nope.rs"]})
        )
        .is_err()
    );
    let outside = env.path("outside.txt");
    std::fs::write(&outside, "").unwrap();
    env.fails(
        &dir,
        &["remember", "x", "--file", outside.to_str().unwrap()],
    );

    assert_eq!(env.json(&dir, &["stale"])["stale_count"], 0);
    commit_file(&dir, "src/a.rs", "2");
    let report = env.json(&dir, &["stale", "--mark-disputed"]);
    assert_eq!(report["stale_count"], 2);
    env.run(&dir, &["revise", &id, "--status", "verified"]);
    assert_eq!(env.json(&dir, &["stale"])["stale_count"], 1);
}

#[test]
fn filters_apply_before_the_candidate_cap() {
    let env = Env::new();
    let dir = env.repo("proj");
    env.remember(
        &dir,
        &[
            "--kind",
            "decision",
            "--tag",
            "Rare",
            "one gizmo mention inside a much longer text about many unrelated subsystems",
        ],
    );
    let mut mcp = Mcp::start(&env, &dir);
    for i in 0..60 {
        mcp.call(
            "brain_remember",
            &json!({"content": format!("gizmo gizmo gizmo {i}")}),
        )
        .unwrap();
    }
    for filter in [["--kind", "decision"], ["--tag", "rare"]] {
        let args = ["gizmo", "--limit", "5", filter[0], filter[1]];
        assert_eq!(env.recall(&dir, &args).len(), 1, "{filter:?}");
    }
}

#[test]
fn passed_deadlines_hide_memories_without_a_sweep() {
    let env = Env::new();
    let dir = env.repo("proj");
    env.remember(&dir, &["freeze until friday"]);
    env.sql("UPDATE memories SET valid_until = '2020-01-01T00:00:00+00:00'");
    assert_eq!(env.recall(&dir, &["freeze"]).len(), 0);
    assert_eq!(env.recall(&dir, &["freeze", "--hybrid"]).len(), 0);
    assert!(!env.run(&dir, &["context"]).contains("freeze"));
    assert_eq!(
        env.recall(&dir, &["freeze", "--include-historical"]).len(),
        1
    );
    let again = env.json(&dir, &["remember", "freeze until friday"]);
    assert_eq!(again["deduplicated"], false);
}

#[test]
fn team_sync_merges_survives_forks_and_does_not_import_trust() {
    let env = Env::new();
    let dir = env.repo("proj");
    let first = env.remember(&dir, &["shared one"]);
    env.remember(&dir, &["shared two"]);
    env.run(&dir, &["team", "push"]);
    let file = dir.join(".brain/team.jsonl");

    // A teammate's fork has another identity, and adds a record of its own.
    let fork = env.path("fork");
    git(
        env.tmp.path(),
        &["clone", "-q", dir.to_str().unwrap(), fork.to_str().unwrap()],
    );
    std::fs::create_dir(fork.join(".brain")).unwrap();
    std::fs::copy(&file, fork.join(".brain/team.jsonl")).unwrap();
    let pulled = env.json(&fork, &["team", "pull"]);
    assert_eq!(pulled["exported_or_imported"], 2);
    let hits = env.recall(&fork, &["shared"]);
    assert!(hits.iter().all(|h| h["memory"]["status"] == "proposed"));
    env.remember(&fork, &["teammate three"]);
    env.run(&fork, &["team", "push"]);
    std::fs::copy(fork.join(".brain/team.jsonl"), &file).unwrap();

    // Pushing before pulling keeps the teammate's record; local retractions are applied.
    env.run(&dir, &["forget", &first]);
    env.run(&dir, &["team", "push"]);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("teammate three") && text.contains("shared two"));
    assert!(!text.contains("shared one"));

    // Pulling an older file does not bring the retracted memory back.
    std::fs::copy(fork.join(".brain/team.jsonl"), &file).unwrap();
    env.run(&dir, &["team", "pull"]);
    assert!(
        env.recall(&dir, &["shared one"])
            .iter()
            .all(|h| h["memory"]["content"] != "shared one")
    );
    assert_eq!(env.recall(&dir, &["teammate"]).len(), 1);
}

#[test]
fn claude_hooks_record_every_turn_with_its_session() {
    let env = Env::new();
    let dir = env.repo("proj");
    let ingest = |payload: &Value| -> Value {
        let mut child = env
            .command(&dir, &["--json", "ingest", "--format", "claude-hook"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        write!(child.stdin.take().unwrap(), "{payload}").unwrap();
        serde_json::from_slice(&child.wait_with_output().unwrap().stdout).unwrap()
    };
    let stop = json!({"hook_event_name": "Stop", "session_id": "s-1"});
    let tool = |id: &str| json!({"hook_event_name": "PostToolUse", "session_id": "s-1", "tool_name": "Bash", "tool_use_id": id});
    for payload in [&stop, &stop, &tool("t1"), &tool("t2")] {
        assert_eq!(ingest(payload)["duplicate"], false);
    }
    assert_eq!(ingest(&tool("t2"))["duplicate"], true);
    let sessions = env.json(&dir, &["log", "sessions"]);
    assert_eq!(sessions[0]["session_id"], "s-1");
    assert_eq!(sessions[0]["event_count"], 4);
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn set_mode(path: &Path, mode: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn stored_data_is_private_to_the_user() {
        let env = Env::new();
        let dir = env.repo("proj");
        // A running server keeps the WAL and shared-memory files on disk.
        let mut mcp = Mcp::start(&env, &dir);
        mcp.call("brain_remember", &json!({"content": "x"}))
            .unwrap();
        let data = env.path("data");
        let files = ["brain.db", "brain.db-wal", "brain.db-shm"].map(|f| data.join(f));
        assert_eq!(mode(&data), 0o700);
        for file in &files {
            assert_eq!(mode(file), 0o600, "{}", file.display());
        }

        // Files left readable by older versions are tightened on open. A directory the user
        // chose is not ours to change once it exists.
        set_mode(&data, 0o755);
        for file in &files {
            set_mode(file, 0o644);
        }
        env.run(&dir, &["status"]);
        for file in &files {
            assert_eq!(mode(file), 0o600, "{}", file.display());
        }
        assert_eq!(mode(&data), 0o755);

        // The default directory belongs to brain, so it is tightened too.
        let home = env.path("home");
        let in_home = |args: &[&str]| {
            let out = env
                .command(&dir, args)
                .env("HOME", &home)
                .env_remove("XDG_DATA_HOME")
                .env_remove("BRAIN_DATA_DIR")
                .output()
                .unwrap();
            assert!(out.status.success());
            serde_json::from_slice::<Value>(&out.stdout).unwrap()
        };
        std::fs::create_dir(&home).unwrap();
        let init = in_home(&["--json", "init"]);
        let default = Path::new(init["database_path"].as_str().unwrap())
            .parent()
            .unwrap()
            .to_path_buf();
        assert!(default.starts_with(&home));
        set_mode(&default, 0o755);
        in_home(&["--json", "status"]);
        assert_eq!(mode(&default), 0o700);

        // Config backups keep the original's permissions.
        let config = dir.join("config.toml");
        std::fs::write(&config, "token = \"t\"\n").unwrap();
        set_mode(&config, 0o600);
        env.run(&dir, &["connect", "codex", "--output", "config.toml"]);
        assert_eq!(mode(&dir.join("config.toml.brain.bak")), 0o600);
    }

    #[test]
    fn wrap_matches_the_exact_command_and_is_transparent() {
        let env = Env::new();
        let dir = env.repo("proj");
        let script = "test -f ok || { echo broken; exit 3; }";
        let wrapped = ["wrap", "--", "sh", "-c", script];

        for _ in 0..2 {
            assert_eq!(env.output(&dir, &wrapped).status.code(), Some(3));
        }
        let hits = env.recall(&dir, &["command", "--tag", "auto-captured"]);
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0]["memory"]["kind"], "negative");

        env.run(&dir, &["wrap", "--", "sh", "-c", "echo unrelated"]);
        let hits = env.recall(&dir, &["command", "--tag", "auto-captured"]);
        assert_eq!(hits[0]["memory"]["kind"], "negative");

        std::fs::write(dir.join("ok"), "").unwrap();
        env.run(&dir, &wrapped);
        let hits = env.recall(&dir, &["command", "--tag", "auto-captured"]);
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0]["memory"]["kind"], "procedural");

        let mut child = env
            .command(&dir, &["wrap", "--", "cat"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(b"piped").unwrap();
        assert_eq!(child.wait_with_output().unwrap().stdout, b"piped");
        let killed = env.output(&dir, &["wrap", "--", "sh", "-c", "kill -9 $$"]);
        assert_eq!(killed.status.code(), Some(137));
    }

    #[test]
    fn wrap_streams_output_and_runs_without_a_usable_database() {
        let env = Env::new();
        let dir = env.repo("proj");
        let mut child = env
            .command(
                &dir,
                &[
                    "wrap",
                    "--",
                    "sh",
                    "-c",
                    "echo first; read line; echo $line",
                ],
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        // The command is still waiting for input, so this line can only arrive by streaming.
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        assert_eq!(line, "first\n");
        child.stdin.take().unwrap().write_all(b"second\n").unwrap();
        assert!(child.wait().unwrap().success());

        let blocked = env.path("blocked");
        std::fs::write(&blocked, "not a directory").unwrap();
        let out = env
            .command(&dir, &["wrap", "--", "sh", "-c", "exit 7"])
            .env("BRAIN_DATA_DIR", &blocked)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(7));
    }

    #[test]
    fn hooks_install_respects_existing_setups() {
        let env = Env::new();
        let dir = env.repo("proj");
        let hooks = dir.join(".git/hooks");
        std::fs::create_dir_all(&hooks).unwrap();
        let python = "#!/usr/bin/env python3\nprint('hi')\n";
        std::fs::write(hooks.join("post-checkout"), python).unwrap();
        let err = env.fails(&dir, &["hooks", "install"]);
        assert!(err.contains("not a shell script"), "{err}");
        assert_eq!(
            std::fs::read_to_string(hooks.join("post-checkout")).unwrap(),
            python
        );
        assert!(!hooks.join("post-commit").exists());

        // Ours runs even though the existing hook exits early, and the existing one still runs.
        std::fs::remove_file(hooks.join("post-checkout")).unwrap();
        std::fs::write(
            hooks.join("post-commit"),
            "#!/bin/sh\ntouch theirs\nexit 0\n",
        )
        .unwrap();
        let fake = env.path("fake brain");
        std::fs::write(&fake, "#!/bin/sh\necho \"$@\" >> ours\n").unwrap();
        git(&dir, &["add", "."]);
        for path in [&fake, &hooks.join("post-commit")] {
            set_mode(path, 0o755);
        }
        env.run(
            &dir,
            &["hooks", "install", "--brain-bin", fake.to_str().unwrap()],
        );
        commit_file(&dir, "b.txt", "b");
        assert!(dir.join("theirs").exists());
        assert!(
            std::fs::read_to_string(dir.join("ours"))
                .unwrap()
                .contains("stale")
        );

        // Linked worktrees share the repository's hooks.
        let worktree = env.path("wt");
        git(&dir, &["worktree", "add", "-q", worktree.to_str().unwrap()]);
        env.run(&worktree, &["hooks", "install"]);

        for (configured, expected) in [(".husky/_", ".husky"), ("tools/hooks", "tools/hooks")] {
            git(&dir, &["config", "core.hooksPath", configured]);
            env.run(&dir, &["hooks", "install"]);
            assert!(
                dir.join(expected).join("post-commit").exists(),
                "{configured}"
            );
        }
        let shared = env.path("shared-hooks");
        git(
            &dir,
            &["config", "core.hooksPath", shared.to_str().unwrap()],
        );
        env.fails(&dir, &["hooks", "install"]);
        assert!(!shared.exists());
    }
}
